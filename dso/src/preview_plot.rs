use super::*;
use std::time::Duration;

const MAX_COLUMNS: f64 = 112.0;
const MAX_ROWS: f64 = 40.0;

fn preview_preset(kind: u32) -> Option<Preset> {
    Preset::ALL.get(kind.checked_sub(1)? as usize).copied()
}

fn preview_pixel(rect: Rect, dpi: f64) -> f64 {
    (1.0 / dpi.max(1.0)).max(rect.size.x / MAX_COLUMNS).max(rect.size.y / MAX_ROWS)
}

#[derive(Default)]
pub(super) struct Preview {
    channel: Option<Channel>,
    last_draw: Option<Instant>,
}

impl DsoPlot {
    pub fn detach_preview(&mut self, detached: bool) {
        self.detached_preview = detached;
    }

    pub fn set_preview_channel(&mut self, channel: Channel) {
        if self.preview.channel.unwrap_or(Channel::Ch1) == channel { return; }
        self.clear_channel(self.preview.channel.unwrap_or(Channel::Ch1).index());
        self.preview = Preview { channel: Some(channel), ..Default::default() };
    }

    pub(super) fn draw_preview(&mut self, cx: &mut Cx2d, rect: Rect) {
        if let Some(state)=cx.get_global_ref::<crate::Instrument>() { self.apply_plot_theme(cx, state.theme); }

        let Some(preset) = preview_preset(self.preview_kind) else { return; };
        let (lo, hi) = cx.turtle_ancestor_clip();
        if rect.size.x < 4.0 || rect.size.y < 4.0 || rect.pos.x >= hi.x || rect.pos.y >= hi.y
            || rect.pos.x + rect.size.x <= lo.x || rect.pos.y + rect.size.y <= lo.y { return; }
        let pixel = preview_pixel(rect, cx.current_dpi_factor());
        let now = Instant::now();
        let channel = self.preview.channel.unwrap_or(Channel::Ch1);
        let i = channel.index();
        let Some(state) = cx.get_global_ref::<Instrument>() else { return; };
        self.appearance=state.appearance;
        if preset == Preset::Wave(RenderMode::Multimeter) {
            let function = state.meter_functions[i];
            let (value, _) = state.pane_meter_readout(channel, function);
            let ink = self.channel_colors(channel).0;
            self.draw_rect.color = self.surface_color;
            self.draw_rect.draw_abs(cx, rect);
            self.draw_rect.color = ink;
            self.draw_rect.draw_abs(cx, rectangle(rect.pos.x + 2., rect.pos.y + 2., 2., (rect.size.y - 4.).max(1.)));
            let size = self.draw_readout.text_style.font_size;
            self.draw_readout.text_style.font_size = (rect.size.y * 0.58).clamp(9., 23.) as f32;
            let tw = Self::text_width(&self.draw_readout, cx, &value).max(1.);
            self.draw_readout.text_style.font_size *= ((rect.size.x - 9.).max(1.) / tw).min(1.) as f32;
            self.draw_readout.draw_abs(cx, rect.pos + dvec2(7., 1.), &value);
            self.draw_readout.text_style.font_size = size;
            return;
        }
        let enabled = state.snapshot.as_ref().and_then(|s| s.channel_enabled).map(|mask| mask[i]);
        let latest = state.snapshot.as_ref().and_then(|s| s.frames[i].as_ref())
            .filter(|f| enabled != Some(false) && now.saturating_duration_since(f.received_at) < Duration::from_secs(3));
        let Some(latest) = latest else {
            if self.preview.last_draw.is_some() {
                self.clear_channel(i);
                self.preview = Preview { channel: Some(channel), ..Default::default() };
            }
            self.draw_rect.color = self.surface_color;
            self.draw_rect.draw_abs(cx, rect);
            if enabled == Some(false) {
                self.preview_example(cx, rect, preset);
            } else {
                self.draw_text.draw_abs(cx, rect.pos + dvec2(4.0, 1.0), "Waiting");
            }
            return;
        };
        if preset == Preset::Wave(RenderMode::Phase) {
            let axes = state.phase_inputs[i];
            let frames = state.channel_frames();
            self.trace_overrides = state.trace_colors;
            self.trace_weight = state.trace_weight;
            self.phase_plot(cx, rect, pixel, i, axes, &frames, false, true, false);
            return;
        }
        let depth = state.waterfall_depth;
        self.trace_weight = state.trace_weight;
        self.trace_overrides = state.trace_colors;
        let frame = latest.clone();
        let spectrum = match preset {
            Preset::Wave(mode) if mode.is_spectrum() => state.spectrum_for(&frame),
            _ => None,
        };
        let meter = if preset == Preset::Meter { MeterTrend::read(&state.meter_history[i], now) } else { None };
        if self.preview.last_draw.replace(now).is_some_and(|t| now.duration_since(t) > Duration::from_secs(3)) {
            self.clear_channel(i);
        }
        let color = self.channel_colors(channel).0;
        if let Preset::Wave(mode) = preset {
            if mode.is_spectrum() {
                if let Some(spectrum) = spectrum {
                    self.spectrum_plot(cx, rect, pixel, mode, depth, Some(&frame), Some(&spectrum), "", channel, "", false, false);
                } else {
                    self.draw_rect.color = self.surface_color;
                    self.draw_rect.draw_abs(cx, rect);
                    self.draw_text.draw_abs(cx, rect.pos + dvec2(4.0, 1.0), "Waiting for FFT");
                }
                return;
            }
        }
        self.draw_rect.color = self.surface_color;
        self.draw_rect.draw_abs(cx, rect);
        if preset == Preset::Meter {
            self.meter_grid(cx, rect, pixel, meter.as_ref(), color);
            let (value, _) = crate::dc_readout(Some(&frame));
            self.draw_text.draw_abs(cx, rect.pos + dvec2(3.0, 1.0), &value);
            return;
        }
        self.draw_rect.begin_many_instances(cx);
        if self.appearance.grid!=crate::display_appearance::Grid::None && self.appearance.grid_brightness>0 {
            self.draw_rect.color=self.appearance.grid_color(self.grid_color,self.surface_color);
            self.draw_rect.draw_abs(cx, rectangle(rect.pos.x, rect.pos.y + 0.5 * rect.size.y, rect.size.x, pixel));
        }
        match preset {
            Preset::Wave(RenderMode::Trace) if !self.appearance.color_grade && !self.appearance.sample_dots => self.live_trace(cx, rect, &frame, pixel, self.appearance.trace_color(color,self.surface_color)),
            Preset::Wave(mode @ (RenderMode::Phosphor | RenderMode::Trace)) => {
                let duration = self.appearance.duration(mode);
                let front = self.phosphor_layer(cx, rect, &frame, pixel, duration);
                let ink = self.waveform_colors(frame.channel).0;
                self.draw_front(cx, rect, &frame, pixel, ink, front);
            }
            Preset::Wave(mode @ (RenderMode::Surface | RenderMode::Waterfall)) => {
                self.draw_history(cx, rect, &frame, pixel, depth, mode == RenderMode::Surface, false);
            }
            _ => {}
        }
        self.draw_rect.end_many_instances(cx);
    }

    // These muted diagrams belong only to an explicitly disabled channel. No
    // example enters acquisition, FFT, history, or the live metering paths.
    fn preview_example(&mut self, cx: &mut Cx2d, rect: Rect, preset: Preset) {
        if preset == Preset::Wave(RenderMode::Phase) {
            let draw = &mut self.draw_meter_stroke;
            draw.begin_stroke(cx, vec4f(0.48, 0.58, 0.64, 1.0), 1.35, 1.0/cx.current_dpi_factor().max(1.0));
            let at = |i: usize| {
                let angle = (i % 32) as f64 * (std::f64::consts::TAU / 32.0);
                let (y, x) = angle.sin_cos();
                rect.pos + dvec2((0.5 + 0.35*x) * rect.size.x, (0.5 + 0.19*x + 0.30*y) * rect.size.y)
            };
            for i in 0..32 { draw.stroke_segment(cx, at(i), at(i+1)); }
            draw.end_many_instances(cx);
            return;
        }
        const WAVE: [f64; 16] = [0.53, 0.36, 0.19, 0.15, 0.29, 0.58, 0.78, 0.83, 0.71, 0.45, 0.30, 0.34, 0.58, 0.74, 0.65, 0.48];
        const FFT: [f64; 16] = [0.86, 0.83, 0.78, 0.14, 0.78, 0.83, 0.75, 0.55, 0.75, 0.82, 0.37, 0.81, 0.84, 0.86, 0.84, 0.88];
        let width = (rect.size.x - 4.0).max(1.0);
        let height = rect.size.y - 3.0;
        let spectral = matches!(preset, Preset::Wave(m) if m.is_spectrum());
        let profile = if spectral { &FFT } else { &WAVE };
        let layers = match preset {
            Preset::Wave(RenderMode::Waterfall | RenderMode::Surface | RenderMode::SpectrumFlyout) => 4,
            Preset::Wave(RenderMode::Phosphor) => 3,
            _ => 1,
        };
        if preset == Preset::Wave(RenderMode::SpectrumScroll) {
            let ramp = self.applied_theme.unwrap_or_default().spectrum_ramp();
            self.draw_rect.begin_many_instances(cx);
            for x in 0..8 {
                for (y, &v) in FFT.iter().step_by(2).enumerate() {
                    let ink = (1.0 - v) as f32 * (0.65 + 0.06 * x as f32);
                    let stop = (ink * 4.0).clamp(0.0, 4.0);
                    let i = (stop as usize).min(3);
                    self.draw_rect.color = ramp[i] + (ramp[i + 1] - ramp[i]) * (stop - i as f32);
                    self.draw_rect.draw_abs(cx, rectangle(rect.pos.x + 2.0 + x as f64 * width / 8.0,
                        rect.pos.y + 1.0 + y as f64 * height / 8.0, width / 8.0, height / 8.0));
                }
            }
            self.draw_rect.end_many_instances(cx);
            return;
        }
        let pixel = 1.0 / cx.current_dpi_factor().max(1.0);
        let knot = |rank: usize, n: usize| {
            let z = rank as f64 / 3.0;
            let scale = 1.0 - 0.42 * z;
            let v = if preset == Preset::Meter { 0.63 - profile[n]*0.16 } else { profile[n] };
            rect.pos + dvec2(2.0 + width * (0.57*(1.0-scale) + scale * n as f64 / 15.0),
                1.0 + height * (0.04*(1.0-scale) + scale * v))
        };
        let draw = &mut self.draw_meter_stroke;
        let mesh = matches!(preset, Preset::Wave(RenderMode::Surface | RenderMode::SpectrumFlyout));
        if mesh {
            draw.begin_stroke(cx, vec4f(0.27, 0.35, 0.38, 1.0), 1.0, pixel);
            for n in (0..16).step_by(2) { draw.stroke_segment(cx, knot(0, n), knot(layers-1, n)); }
            draw.end_many_instances(cx);
        }
        for rank in (0..layers).rev() {
            let value = 0.69 - rank as f32 * 0.11;
            draw.begin_stroke(cx, vec4f(value*0.83, value*0.97, value, 1.0), 1.6, pixel);
            for n in 0..15 { draw.stroke_segment(cx, knot(rank, n), knot(rank, n + 1)); }
            draw.end_many_instances(cx);
        }
    }
}

// The tile widgets continue to own their geometry, clipped scroll positions,
// and renderer caches. At rest only their small images paint over the
// cached controls. During a fade they paint inside the sheet so the whole menu
// changes opacity together. The layer owns no pointer targets.
#[derive(Script, ScriptHook, Widget)]
pub struct DsoPreviewLayer {
    #[uid] uid: WidgetUid,
    #[walk] walk: Walk,
    #[redraw] #[rust] area: Area,
    #[rust] tiles: Vec<WidgetRef>,
    #[rust] pub active: bool,
}

impl DsoPreviewLayer {
    pub(crate) fn bind(&mut self, tiles: &[WidgetRef]) { self.tiles = tiles.to_vec(); }
}

impl Widget for DsoPreviewLayer {
    fn handle_event(&mut self, _cx: &mut Cx, _event: &Event, _scope: &mut Scope) {}
    fn draw_walk(&mut self, cx: &mut Cx2d, _scope: &mut Scope, walk: Walk) -> DrawStep {
        cx.walk_turtle_with_area(&mut self.area, walk);
        if self.active {
            for tile in &self.tiles {
                let Some(mut plot) = tile.borrow_mut::<DsoPlot>() else { continue; };
                let Some((rect, clip)) = plot.preview_slot else { continue; };
                if clip.size.x <= 0.0 || clip.size.y <= 0.0 || !rect.intersects(clip) { continue; }
                cx.push_clip_rect(clip);
                plot.draw_preview(cx, rect);
                cx.pop_clip_rect();
            }
        }
        DrawStep::done()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn menu_tiles_preserve_the_original_slots_and_bound_preview_pixels() {
        for (i, preset) in Preset::ALL.into_iter().enumerate() {
            assert_eq!(preview_preset(i as u32 + 1), Some(preset));
        }
        assert_eq!(preview_preset(8), Some(Preset::Meter));
        assert_eq!(preview_preset(0), None);
        assert_eq!(preview_preset(9), Some(Preset::Wave(RenderMode::Phase)));
        assert_eq!(preview_preset(10), Some(Preset::Wave(RenderMode::Multimeter)));
        assert_eq!(preview_preset(11), None);
        let multimeter = Preset::Wave(RenderMode::Multimeter);
        assert_eq!(Preset::Wave(RenderMode::Phase).step(1), multimeter);
        assert_eq!(multimeter.step(1), Preset::Wave(RenderMode::Trace));
        assert_eq!(Preset::Wave(RenderMode::Trace).step(-1), multimeter);
        assert!(!multimeter.is_wave());
        for (w, h, dpi) in [(76.0, 25.0, 1.0), (152.0, 54.0, 2.0), (900.0, 600.0, 3.0)] {
            let pixel = preview_pixel(rectangle(0.0, 0.0, w, h), dpi);
            assert!((w / pixel).ceil() <= MAX_COLUMNS && (h / pixel).ceil() <= MAX_ROWS);
        }
    }
}
