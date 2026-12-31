//! What lies over the traces of a pane: math, a spectrum and the digital lanes.
use super::*;
use crate::{capture::{LogicSnapshot, LogicTrace}, logic_plot::{project, rail, DigitalColumn}, pane_overlays::PaneOverlay, spectrum::Spectrum};

/// Height of a digital lane, and the part of a pane that the lanes may cover.
const LANE: f64 = 16.;
const LANES_SHARE: f64 = 0.42;

/// The digital lines of one pane, projected onto its columns.
#[derive(Default)]
pub(super) struct LogicLanes { key: Option<(u64, [u64; 4], usize, usize)>, columns: Vec<DigitalColumn> }

/// Names under the header: each has its ink, and the channel that a tap on it selects.
#[derive(Default)]
pub(super) struct Legend { names: TextLines, marks: Vec<(Vec4f, Option<usize>)> }

impl Legend {
    pub(super) fn clear(&mut self) {
        self.names.clear();
        self.marks.clear();
    }

    pub(super) fn push(&mut self, name: impl Display, ink: Vec4f, channel: Option<usize>) {
        self.names.push(name);
        self.marks.push((ink, channel));
    }
}

/// The digital record whose lanes a pane can show.
fn shown_trace(logic: &LogicSnapshot) -> Option<&LogicTrace> {
    logic.trace.as_deref().filter(|t| logic.enabled == Some(true) && logic.probe != Some(false) && !t.words.is_empty())
}

/// Names the digital lanes, or what keeps them away.
fn logic_name(logic: Option<&LogicSnapshot>) -> impl Display + '_ {
    fmt::from_fn(move |f| {
        let Some(logic) = logic else { return f.write_str("LA unavailable") };
        if shown_trace(logic).is_none() {
            return if logic.enabled == Some(false) { f.write_str("LA off") } else if logic.status.is_empty() { f.write_str("LA waiting") } else { write!(f, "LA  {}", logic.status) };
        }
        match logic.lines.count_ones() {
            0 => f.write_str("LA: no lines on"),
            1 => write!(f, "LA  D{}", logic.lines.trailing_zeros()),
            count => write!(f, "LA  {count} lines"),
        }
    })
}

impl DsoPlot {
    /// The math and digital inks, which no channel has.
    fn overlay_inks(&self) -> (Vec4f, Vec4f) {
        let [math, logic] = if self.applied_theme.unwrap_or_default().light_ink() { [0x9a4f00ff, 0x0a6a60ff] } else { [0xffb45cff, 0x97dfcfff] };
        (Vec4f::from_u32(math), Vec4f::from_u32(logic))
    }

    /// Draws the overlays of a pane on its time axis, which is `plot`'s: the front of a history in
    /// perspective leaves a part of the pane free. Adds their names to `names`, and returns the
    /// bottom of the room that they leave for these.
    pub(super) fn pane_overlays(&mut self, cx: &mut Cx2d, pane: Rect, plot: Rect, pixel: f64, primary: usize, data: &PlotReadings, names: &mut Legend) -> f64 {
        let carrier = |kind: PaneOverlay| data.overlays[primary][kind as usize];
        let mut bottom = plot.pos.y + plot.size.y - if data.overlays_visible && self.appearance.show_scale { 20. } else { 3. };
        let fft_ink = self.draw_readout.color;
        let fft = carrier(PaneOverlay::Fft).map(|_| self.fft_overlay(cx, plot, pixel, primary, data));
        if let Some(view) = carrier(PaneOverlay::Math) {
            let ink = self.overlay_inks().0;
            self.math_overlay(cx, plot, pixel, view, data.math[view], &data.frames, ink, names);
        }
        if let Some(name) = fft { names.push(name, fft_ink, None); }
        if carrier(PaneOverlay::Logic).is_some() {
            let ink = self.overlay_inks().1;
            let (text, top) = self.logic_overlay(cx, plot, pixel, bottom, primary, data, ink);
            names.push(text, ink, None);
            bottom = top;
        }
        let frame = data.frames[primary].as_deref();
        let strip = frame.and_then(|f| cx.get_global_ref::<crate::Instrument>()?.usb_strip(Some(f), crate::usb_passthrough::window_of(f, self.wave_zoom), &mut self.usb.marks));
        if let Some(strip) = strip {
            let skin = crate::usb_strip::Skin::new(self.applied_theme.unwrap_or_default());
            // Over the time scale, which stands at the end of the pane, or over the digital lanes.
            let below = if carrier(PaneOverlay::Logic).is_some() { 0. } else { pane.pos.y + pane.size.y - plot.pos.y - plot.size.y };
            let track = rectangle(plot.pos.x, bottom + below - crate::usb_strip::HEIGHT, plot.size.x, crate::usb_strip::HEIGHT);
            crate::usb_strip::draw(cx, (&mut self.draw_rect, &mut self.draw_text), &skin, strip, [pane, plot, track], pixel, &mut self.usb);
            bottom = bottom.min(track.pos.y);
        }
        bottom
    }

    fn fft_overlay(&mut self, cx: &mut Cx2d, plot: Rect, pixel: f64, i: usize, data: &PlotReadings) -> impl Display + 'static {
        let name = |reading: Option<(f64, f32)>| fmt::from_fn(move |f| {
            let Some((nyquist_hz, reference)) = reading else { return f.write_str("FFT waiting") };
            write!(f, "FFT  0–{}", Quantity::hertz(nyquist_hz, 3))?;
            if plot.size.x >= 500. { write!(f, "  {reference:.0} dBV top")?; }
            Ok(())
        });
        let ready = data.frames[i].as_deref().zip(data.spectra[i].as_deref()).filter(|(f, s)| spectrum_plot::drawable(f, s));
        let Some((frame, spectrum)) = ready else {
            self.fft_inks[i] = None;
            return name(None);
        };
        let reference = self.fft_ink(cx, i, frame, spectrum, plot.size.x, pixel);
        if let Some(line) = &mut self.fft_inks[i] { line.draw(cx, &mut self.draw_spectrum, plot, pixel, reference, None, 0.62); }
        name(Some((spectrum.nyquist_hz, reference)))
    }

    /// Lanes along the bottom of the pane. Every column shows the same time as the traces above it.
    fn logic_overlay<'a>(&mut self, cx: &mut Cx2d, plot: Rect, pixel: f64, bottom: f64, primary: usize, data: &'a PlotReadings, ink: Vec4f) -> (impl Display + 'a, f64) {
        let name = logic_name(data.logic.as_deref());
        let Some((trace, lines)) = data.logic.as_deref().and_then(|l| Some((shown_trace(l)?, l.lines))).filter(|(_, lines)| *lines != 0) else { return (name, bottom) };
        let count = lines.count_ones();
        let lane = (plot.size.y * LANES_SHARE / f64::from(count)).min(LANE);
        let height = lane * f64::from(count) + 6.;
        let plate = rectangle(plot.pos.x, bottom - height, plot.size.x, height);
        let (center, div) = data.waves[primary].as_deref().map(|f| (f.delay_seconds, displayed_time_div(f, self.wave_zoom)))
            .or_else(|| data.horizontal.map(|(div, delay)| (delay, div)))
            .unwrap_or((trace.x_origin + 0.5 * trace.words.len() as f64 * trace.x_increment, 0.1 * trace.words.len() as f64 * trace.x_increment));
        let width = (plot.size.x / pixel).ceil().max(1.) as usize;
        let key = (trace.hardware_frames, [trace.x_origin, trace.x_increment, center, div].map(f64::to_bits), trace.words.len(), width);
        let mut lanes = std::mem::take(&mut self.logic_lanes[primary]);
        if lanes.key != Some(key) {
            project(trace, center - 5. * div, 10. * div, width, &mut lanes.columns);
            lanes.key = Some(key);
        }
        let mut back = self.surface_color;
        back.w = 0.5;
        self.draw_rect.begin_many_instances(cx);
        self.draw_rect.color = back;
        self.draw_rect.draw_abs(cx, plate);
        self.draw_rect.color = vec4f(ink.x, ink.y, ink.z, 0.55);
        self.draw_rect.draw_abs(cx, rectangle(plate.pos.x, plate.pos.y, plate.size.x, pixel));
        let weight = self.line_weight().min(lane * 0.16).max(pixel);
        let on = || (0..16).filter(|n| lines & (1 << n) != 0).enumerate().map(|(row, n)| (n, plate.pos.y + 3. + lane * row as f64));
        for (n, y) in on() {
            rail(&mut self.draw_rect, cx, &lanes.columns, 1 << n, rectangle(plot.pos.x, y, plot.size.x, lane), plot.size.x / width as f64, weight, ink);
        }
        self.draw_rect.end_many_instances(cx);
        self.logic_lanes[primary] = lanes;
        back.w = 0.84;
        if data.overlays_visible && lane >= 8. {
            let old = (self.draw_text.color, self.draw_text.font_scale);
            (self.draw_text.color, self.draw_text.font_scale) = (ink, (lane / 16.).clamp(0.6, 1.) as f32);
            for (n, y) in on() {
                let text = rewrite(&mut self.line_text, format_args!("D{n}"));
                let width = Self::text_width(&self.draw_text, cx, text);
                self.draw_rect.color = back;
                self.draw_rect.draw_abs(cx, rectangle(plot.pos.x + 4., y + 1., width + 6., lane - 2.));
                self.draw_text.draw_abs(cx, dvec2(plot.pos.x + 7., y + (lane - 14. * f64::from(self.draw_text.font_scale)) * 0.5), text);
            }
            (self.draw_text.color, self.draw_text.font_scale) = old;
        }
        (name, plate.pos.y)
    }

    /// Names in rows from `y` on, `step` apart and none above `top`. Returns the top of the last.
    pub(super) fn legend(&mut self, cx: &mut Cx2d, plot: Rect, y: f64, step: f64, top: f64, Legend { names, marks }: &Legend) -> f64 {
        let left = plot.pos.x + 10.;
        let (mut x, mut y, mut last) = (left, y, f64::INFINITY);
        let old = self.draw_readout.color;
        for (n, (ink, channel)) in marks.iter().enumerate() {
            let text = names.get(n);
            let w = Self::text_width(&self.draw_readout, cx, text);
            if x + w > plot.pos.x + plot.size.x - 4. && x > left {
                x = left;
                y += step;
            }
            if y < top || y > plot.pos.y + plot.size.y - 20. { break; }
            self.draw_readout.color = *ink;
            self.annotation(cx, dvec2(x, y), text, w, true);
            if let Some(i) = channel { self.channel_targets[*i] = Some(ChannelTarget::Label(rectangle(x - 4., y - 4., w + 8., 25.))); }
            last = y;
            x += w + 15.;
        }
        self.draw_readout.color = old;
        last
    }

    /// The other spectra of a pane, for the grid of the one that leads it.
    pub(super) fn shared_spectra<'a>(group: u8, lead: usize, data: &'a PlotReadings) -> SharedSpectra<'a> {
        std::array::from_fn(|i| {
            if i == lead || group & (1 << i) == 0 { return None; }
            data.frames[i].as_deref().zip(data.spectra[i].as_deref()).filter(|(f, s)| spectrum_plot::drawable(f, s))
        })
    }
}

pub(super) type SharedSpectra<'a> = [Option<(&'a Frame, &'a Spectrum)>; 4];
pub(super) type SharedLogic = Option<Arc<LogicSnapshot>>;

#[test]
fn the_digital_name_tells_its_lines_or_what_keeps_them_away() {
    let name = |logic: &LogicSnapshot| logic_name(Some(logic)).to_string();
    assert_eq!(logic_name(None).to_string(), "LA unavailable");
    let mut logic = LogicSnapshot { status: "Probe disconnected".into(), ..Default::default() };
    assert_eq!(name(&logic), "LA  Probe disconnected");
    logic.status.clear();
    assert_eq!(name(&logic), "LA waiting");
    logic.enabled = Some(false);
    assert_eq!(name(&logic), "LA off");
    logic.enabled = Some(true);
    logic.trace = Some(Arc::new(LogicTrace { words: vec![0, 1], x_increment: 1., x_origin: 0., hardware_frames: 1 }));
    for (lines, text) in [(0, "LA: no lines on"), (8, "LA  D3"), (9, "LA  2 lines")] {
        logic.lines = lines;
        assert_eq!(name(&logic), text);
    }
}
