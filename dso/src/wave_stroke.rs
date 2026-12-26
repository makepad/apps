use super::*;

/// A physical display column covers the portion of the piecewise-linear record
/// between its edges. Keep the positions of both actual extrema inside it.
/// Each is a position in the record and its volts.
struct Interval {
    a: (f64, f64),
    b: (f64, f64),
    top: (f64, f64),
    bottom: (f64, f64),
}

#[derive(Clone, Copy)]
struct Projection<'a> {
    extrema: &'a [(u32,u32)],
    first: f64,
    span: f64,
    scale: f64,
    offset: f64,
    pixel: f64,
}

impl Projection<'_> {
    fn display(cal: &PlotCalibration) -> Self {
        let span = cal.seconds_per_div * 10.;
        Self { extrema: &[], first: (cal.delay_seconds - span*0.5 - cal.x_origin)/cal.x_increment,
            span: span/cal.x_increment, scale: cal.volts_per_div, offset: cal.offset_volts, pixel: cal.pixel }
    }
    fn y(&self, plot: Rect, volts: f64) -> f64 { (0.5 - (volts + self.offset) / (8.0 * self.scale)) * plot.size.y }
}

// The block index contains the actual sample positions, including isolated
// peaks. Reusing it bounds work when a full-memory record spans millions of points.
fn candidates(mut start: usize, end: usize, extrema: &[(u32, u32)], mut visit: impl FnMut(usize)) {
    if !extrema.is_empty() {
        let size = crate::raw_record::PEAK_BLOCK;
        let aligned = start.next_multiple_of(size).min(end);
        for i in start..aligned { visit(i); }
        start = aligned;
        while start + size <= end {
            let (min, max) = extrema[start / size];
            visit(min as usize);
            visit(max as usize);
            start += size;
        }
    }
    for i in start..end { visit(i); }
}

fn intervals(plot: Rect, samples: &[f32], axis: Projection<'_>, mut emit: impl FnMut(usize, Interval)) {
    if samples.is_empty() || !(axis.span.is_finite() && axis.span > 0. && axis.scale > 0.) { return; }
    let start = axis.first;
    let samples_per_px = axis.span / plot.size.x;
    let last = (samples.len() - 1) as f64;
    // Where one column ends the next begins.
    let mut edge = None;
    for col in 0..(plot.size.x/axis.pixel).ceil() as usize {
        let left = start + col as f64 * axis.pixel * samples_per_px;
        let right = start + ((col + 1) as f64 * axis.pixel).min(plot.size.x) * samples_per_px;
        if right < 0.0 || left > last { continue; }
        let a = left.clamp(0.0, last);
        let b = right.clamp(a, last);
        let first = edge.unwrap_or_else(|| sample_at(samples, a));
        let end = sample_at(samples, b);
        edge = Some(end);
        let mut high = (a, first);
        let mut low = high;
        let mut include = |i:usize| {
            let value = f64::from(samples[i]);
            if value > high.1 { high = (i as f64, value); }
            if value < low.1 { low = (i as f64, value); }
        };
        candidates(a.ceil() as usize, b.floor() as usize + 1, axis.extrema, &mut include);
        if end > high.1 { high = (b, end); }
        if end < low.1 { low = (b, end); }
        emit(col, Interval { a: (a, first), b: (b, end), top: high, bottom: low });
    }
}

pub(super) fn trace_columns(plot: Rect, frame: &Frame, cal: &PlotCalibration, mut emit: impl FnMut(usize, f64, f64)) {
    let axis = Projection::display(cal);
    intervals(plot, &frame.samples, axis, |col, r| {
        let top = (axis.y(plot, r.top.1) - cal.pixel * 0.7).max(0.0);
        let bottom = (axis.y(plot, r.bottom.1) + cal.pixel * 0.7).min(plot.size.y);
        if bottom > top { emit(col, top, bottom); }
    });
}

#[derive(Clone, Copy)]
pub(super) struct Segment { a: Vec2f, b: Vec2f }

fn sample_dots(plot: Rect, samples: &[f32], axis: Projection<'_>, out: &mut Vec<Segment>) {
    out.clear();
    if samples.is_empty() || axis.span <= 0.0 || axis.scale <= 0.0 { return; }
    let columns = (plot.size.x / axis.pixel).ceil() as usize;
    if columns == 0 { return; }
    let bound = |n: f64| (n.max(0.0) as usize).min(samples.len());
    let mut point = |i: usize| {
        let y = axis.y(plot, f64::from(samples[i]));
        if !(0.0..=plot.size.y).contains(&y) { return; }
        let x = (i as f64 - axis.first) / axis.span * plot.size.x;
        let at = vec2f(x as f32, y as f32);
        out.push(Segment { a: at, b: at });
    };
    let end = bound((axis.first + axis.span).floor() + 1.0);
    if axis.span <= 4.0 * columns as f64 {
        for i in bound(axis.first.ceil())..end { point(i); }
        return;
    }
    // In a dense column, preserve both true extrema as unconnected samples.
    // This is also the representation used for the full-record overview.
    let per_column = axis.span * axis.pixel / plot.size.x;
    let mut start = bound(axis.first.ceil());
    for col in 0..columns {
        let stop = if col + 1 == columns { end } else { bound((axis.first + (col+1) as f64 * per_column).ceil()) };
        if start >= stop { continue; }
        let (mut low, mut high) = (start, start);
        candidates(start, stop, axis.extrema, |i| {
            if samples[i] < samples[low] { low = i; }
            if samples[i] > samples[high] { high = i; }
        });
        point(low);
        if high != low { point(high); }
        start = stop;
    }
}

fn push_segment(out: &mut Vec<Segment>, a: Vec2f, b: Vec2f) {
    // Long runs of identical ADC values are exactly one line.
    if let Some(last) = out.last_mut() {
        if last.b == a && b.y == a.y && last.a.y == a.y {
            last.b = b;
            return;
        }
    }
    out.push(Segment { a, b });
}

fn trace_segments(plot: Rect, samples: &[f32], axis: Projection<'_>, out: &mut Vec<Segment>) {
    out.clear();
    let mut append = |from: Vec2d, to: Vec2d| {
        // The measured centerline can lie far off screen. Clip before
        // converting to GPU precision, allowing the maximum pen radius.
        let lo = -8.0;
        let hi = plot.size.y + 8.0;
        if from.y.max(to.y) < lo || from.y.min(to.y) > hi { return; }
        let clipped = |p: Vec2d| {
            let y = p.y.clamp(lo, hi);
            let x = if y == p.y { p.x } else { from.x + (to.x-from.x) * ((y-from.y)/(to.y-from.y)) };
            vec2f(x as f32, y as f32)
        };
        push_segment(out, clipped(from), clipped(to));
    };
    if samples.is_empty() || !(axis.span.is_finite() && axis.span > 0. && axis.scale > 0.) { return; }
    // With no more samples than columns, the lines between the samples are fewer than the columns' pieces.
    if axis.span * axis.pixel <= plot.size.x {
        let last = (samples.len() - 1) as f64;
        let (from, to) = (axis.first.max(0.), (axis.first + axis.span).min(last));
        if from > to { return; }
        let point = |sample: f64| dvec2((sample - axis.first) / axis.span * plot.size.x,
            axis.y(plot, sample_at(samples, sample)));
        let mut prev = point(from);
        for next in (from.floor() as usize + 1..to.ceil() as usize).map(|i| i as f64).chain([to]) {
            let next = point(next);
            append(prev, next);
            prev = next;
        }
        return;
    }
    let samples_per_px = axis.span / plot.size.x;
    let point = |(sample, volts): (f64, f64)| dvec2((sample - axis.first) / samples_per_px, axis.y(plot, volts));
    intervals(plot, samples, axis, |_, r| {
        let (mut prev, end) = (point(r.a), point(r.b));
        let (first, second) = if r.top.0 <= r.bottom.0 { (r.top, r.bottom) } else { (r.bottom, r.top) };
        for p in [first, second].map(point) {
            if p != prev && p != end { append(prev, p); prev = p; }
        }
        append(prev, end);
    });
}

// Use the same 64 calibrated min/max pairs as a preview history row. A
// narrow pulse survives even when it lies between the tile's pixel centres.
fn preview_segments(plot: Rect, frame: &Frame, cal: &PlotCalibration, out: &mut Vec<Segment>) {
    let mut row = [0.0; 64 * 4];
    reduce_history(frame, cal.seconds_per_div, &mut row);
    out.clear();
    let mut previous = None;
    for pair in row.chunks_exact(2) {
        if pair[0] < 0.0 { previous = None; continue; }
        let b = vec2f(pair[0] * plot.size.x as f32, pair[1] * plot.size.y as f32);
        if let Some(a) = previous {
            if a != b { push_segment(out, a, b); }
        }
        previous = Some(b);
    }
}

pub(super) struct TraceRecord {
    hardware_id: Option<u64>,
    calibration: PlotCalibration,
    segments: Vec<Segment>,
}

impl DrawMeterStroke {
    pub(super) fn begin_stroke(&mut self, cx: &mut Cx2d, color: Vec4f, weight: f64, pixel: f64) {
        self.ink = color;
        self.brush = vec2f((0.5 * weight.max(0.7 * pixel)) as f32, (0.58 * pixel) as f32);
        self.begin_many_instances(cx);
    }

    pub(super) fn stroke_segment(&mut self, cx: &mut Cx2d, a: Vec2d, b: Vec2d) {
        let pad = f64::from(self.brush.x + self.brush.y);
        let x = a.x.min(b.x) - pad;
        let y = a.y.min(b.y) - pad;
        self.segment = vec4f((a.x-x) as f32, (a.y-y) as f32, (b.x-x) as f32, (b.y-y) as f32);
        self.draw_abs(cx, rectangle(x, y, (a.x-b.x).abs() + 2.0*pad, (a.y-b.y).abs() + 2.0*pad));
    }
}

impl DsoPlot {
    pub(super) fn raw_stroke(&mut self, cx: &mut Cx2d, rect: Rect, samples: &[f32], first: f64,
        span: f64, scale: f64, offset: f64, weight: f64, ink: Vec4f, pixel: f64, extrema: &[(u32,u32)], dots: bool) {
        let axis = Projection { first, span, scale, offset, pixel, extrema };
        if dots { sample_dots(rect, samples, axis, &mut self.raw_segments); }
        else { trace_segments(rect, samples, axis, &mut self.raw_segments); }
        cx.push_clip_rect(rect);
        self.draw_meter_stroke.begin_stroke(cx, ink, weight, pixel);
        for s in &self.raw_segments {
            self.draw_meter_stroke.stroke_segment(cx, rect.pos + dvec2(s.a.x.into(), s.a.y.into()),
                rect.pos + dvec2(s.b.x.into(), s.b.y.into()));
        }
        self.draw_meter_stroke.end_many_instances(cx);
        cx.pop_clip_rect();
    }

    pub(super) fn line_weight(&self) -> f64 {
        if self.preview_kind != 0 { self.trace_weight.clamp(0.8, 1.8) }
        else { self.trace_weight.clamp(0.6, 12.0) }
    }

    pub(super) fn stroke_front(&mut self, cx: &mut Cx2d, plot: Rect, frame: &Frame, pixel: f64,
        ink: Vec4f, excitation: Option<f32>) {
        let weight = self.line_weight();
        let cal = PlotCalibration::new(plot, pixel, frame, self.wave_zoom);
        let cache = &mut self.live_records[frame.channel.index()];
        // Every warm-up frame shares the same flat stroke at a given calibration.
        let hardware_id = (!frame.synthetic_warmup).then_some(frame.hardware_frames);
        if cache.as_ref().is_none_or(|r| r.hardware_id != hardware_id || r.calibration != cal) {
            let mut segments = cache.take().map(|r| r.segments).unwrap_or_default();
            if self.preview_kind != 0 { preview_segments(plot, frame, &cal, &mut segments); }
            else { trace_segments(plot, &frame.samples, Projection::display(&cal), &mut segments); }
            *cache = Some(TraceRecord { hardware_id, calibration: cal, segments });
        }
        self.draw_rect.end_many_instances(cx);
        cx.push_clip_rect(plot);
        let draw = if let Some(t) = excitation {
            self.draw_fading_stroke.excitation = t;
            &mut self.draw_fading_stroke.draw_super
        } else { &mut self.draw_meter_stroke };
        draw.begin_stroke(cx, ink, weight, pixel);
        for s in &cache.as_ref().unwrap().segments {
            draw.stroke_segment(cx, plot.pos + dvec2(f64::from(s.a.x), f64::from(s.a.y)),
                plot.pos + dvec2(f64::from(s.b.x), f64::from(s.b.y)));
        }
        draw.end_many_instances(cx);
        cx.pop_clip_rect();
        self.draw_rect.begin_many_instances(cx);
    }

    pub(super) fn live_trace(&mut self, cx: &mut Cx2d, plot: Rect, frame: &Frame, pixel: f64, ink: Vec4f) {
        self.stroke_front(cx, plot, frame, pixel, ink, None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preview_strokes_retain_both_peaks_in_at_most_128_points() {
        let f = test_waveform(1);
        let rect = rectangle(0.0, 0.0, 160.0, 32.0);
        let mut segments = Vec::new();
        preview_segments(rect, &f, &PlotCalibration::new(rect, 1.0, &f, false), &mut segments);
        assert!(segments.len() < 128);
        assert!(segments.iter().any(|s| s.b.y == 23.0));
        assert!(segments.iter().any(|s| s.b.y == 7.0));
    }

    #[test]
    fn raw_dots_are_original_samples_with_no_intermediate_voltages() {
        let samples = [0.0, 0.5, -0.5, 0.0];
        let plot = rectangle(0.0, 0.0, 100.0, 80.0);
        let mut dots = Vec::new();
        let axis = Projection { first: 0.5, span: 2.0, scale: 0.5, offset: 0.0, pixel: 1.0, extrema: &[] };
        sample_dots(plot, &samples, axis, &mut dots);
        assert_eq!(dots.len(), 2);
        assert_eq!((dots[0].a, dots[1].a), (vec2f(25.0, 30.0), vec2f(75.0, 50.0)));
        assert!(dots.iter().all(|p| p.a == p.b));
        let mut dense = vec![0.0; 32768];
        dense[23733] = -1.0;
        let peaks = crate::raw_record::block_extrema(&dense);
        let axis = Projection { first: 0.0, span: 32767.0, extrema: &peaks, ..axis };
        sample_dots(plot, &dense, axis, &mut dots);
        assert!(dots.len() <= 200);
        assert!(dots.iter().any(|s| s.a.y == 60.0 && (s.a.x - 100.0 * 23733.0 / 32767.0).abs() < 1e-5));
    }

    #[test]
    fn thick_pen_keeps_adjacent_opposing_subpixel_spikes_in_acquisition_order() {
        let mut f = test_waveform(30);
        f.samples.fill(0.0);
        f.samples[239] = -2.0;
        f.samples[240] = 2.0;
        let rect = rectangle(11.0, 22.0, 16.0, 120.0);
        let cal = PlotCalibration::new(rect, 1.0, &f, false);
        let mut segments = Vec::new();
        trace_segments(rect, &f.samples, Projection::display(&cal), &mut segments);
        let p = |n: usize| {
            let x = ((f.x_origin + n as f64 * f.x_increment - f.delay_seconds) / (10.0*f.seconds_per_div) + 0.5) * rect.size.x;
            let y = (0.5 - (f64::from(f.samples[n]) + f.offset_volts) / (8.0*f.volts_per_div)) * rect.size.y;
            vec2f(x as f32,y as f32)
        };
        let (a,b) = (p(239),p(240));
        assert!((b.x-a.x)>0.0 && (b.x-a.x)<1.0);
        assert!(segments.iter().any(|s| s.a == a && s.b == b));
        // The capture ends inside the right edge. Its outlined pen never
        // extends the underlying centerline beyond the measured data.
        assert_eq!(segments.last().unwrap().b.x,p(f.samples.len()-1).x);
        f.samples.fill(0.0);
        trace_segments(rect,&f.samples,Projection::display(&cal),&mut segments);
        assert_eq!(segments.len(),1);
        assert_eq!(segments[0].a.y,segments[0].b.y);
    }

    #[test]
    fn a_sparse_record_is_the_lines_between_its_samples_cut_at_the_edges_of_the_plot() {
        let samples = [0.0, 1.0, -1.0, 0.5, 0.0];
        let plot = rectangle(0.0, 0.0, 300.0, 80.0);
        let axis = Projection { first: 0.5, span: 3.0, scale: 0.5, offset: 0.0, pixel: 0.5, extrema: &[] };
        let mut out = Vec::new();
        trace_segments(plot, &samples, axis, &mut out);
        let ends: Vec<_> = out.iter().map(|s| (s.a.x, s.a.y)).chain([(out[3].b.x, out[3].b.y)]).collect();
        assert_eq!(ends, [(0.0, 30.0), (50.0, 20.0), (150.0, 60.0), (250.0, 30.0), (300.0, 35.0)]);
        // The record ends inside the plot, and so does its line.
        trace_segments(plot, &samples, Projection { first: 2.0, span: 4.0, ..axis }, &mut out);
        assert_eq!((out.len(), out[1].b.x), (2, 150.0));
        trace_segments(plot, &samples, Projection { first: 6.0, ..axis }, &mut out);
        assert!(out.is_empty());
    }
}
