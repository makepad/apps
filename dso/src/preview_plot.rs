use super::*;
use std::time::Duration;

const MAX_COLUMNS: f64 = 112.0;
const MAX_ROWS: f64 = 40.0;
pub(super) const HISTORY_ROWS: usize = 4;

fn preview_preset(kind: u32) -> Option<Preset> {
    Preset::ALL.get(kind.checked_sub(1)? as usize).copied()
}

fn preview_pixel(rect: Rect, dpi: f64) -> f64 {
    (1.0 / dpi.max(1.0)).max(rect.size.x / MAX_COLUMNS).max(rect.size.y / MAX_ROWS)
}

fn preview_frame(state: &Instrument, i: usize, now: Instant) -> (bool, Option<&Arc<Frame>>) {
    let Some(snapshot) = &state.snapshot else { return (false, None); };
    let disabled = snapshot.channel_enabled.is_some_and(|mask| !mask[i]);
    let latest = snapshot.frames[i].as_ref()
        .filter(|f| !disabled && now.saturating_duration_since(f.received_at) < Duration::from_secs(3));
    (disabled, latest)
}

#[derive(Default)]
pub(super) struct Preview {
    channel: Option<Channel>,
    last_draw: Option<Instant>,
    pub(super) moved: bool,
}

impl DsoPlot {
    pub fn set_preview_channel(&mut self, channel: Channel) {
        if self.preview.channel.unwrap_or(Channel::Ch1) == channel { return; }
        self.clear_channel(self.preview.channel.unwrap_or(Channel::Ch1).index());
        self.preview = Preview { channel: Some(channel), ..Default::default() };
    }

    pub(super) fn draw_preview(&mut self, cx: &mut Cx2d, rect: Rect) {
        if let Some(theme)=cx.get_global_ref::<crate::Instrument>().map(|state| state.theme) { self.apply_plot_theme(cx, theme); }

        let Some(preset) = preview_preset(self.preview_kind) else { return; };
        if rect.size.x < 4.0 || rect.size.y < 4.0 { return; }
        if !self.detached_preview {
            let (lo, hi) = cx.turtle_ancestor_clip();
            if rect.pos.x >= hi.x || rect.pos.y >= hi.y
                || rect.pos.x + rect.size.x <= lo.x || rect.pos.y + rect.size.y <= lo.y { return; }
        }
        let pixel = preview_pixel(rect, cx.current_dpi_factor());
        let now = Instant::now();
        let channel = self.preview.channel.unwrap_or(Channel::Ch1);
        let i = channel.index();
        let Some(state) = cx.get_global_ref::<Instrument>() else { return; };
        self.appearance=state.appearance;
        if preset == Preset::Wave(RenderMode::Multimeter) {
            let function = state.meter_functions[i];
            let mut text = self.meter_texts[i].take().unwrap_or_default();
            state.write_pane_meter(channel, function, &mut text);
            let value = &text.0;
            let ink = self.channel_colors(channel).0;
            self.draw_rect.color = self.surface_color;
            self.draw_rect.draw_abs(cx, rect);
            self.draw_rect.color = ink;
            self.draw_rect.draw_abs(cx, rectangle(rect.pos.x + 2., rect.pos.y + 2., 2., (rect.size.y - 4.).max(1.)));
            let size = self.draw_readout.text_style.font_size;
            self.draw_readout.text_style.font_size = (rect.size.y * 0.58).clamp(9., 23.) as f32;
            let tw = Self::text_width(&self.draw_readout, cx, value).max(1.);
            self.draw_readout.text_style.font_size *= ((rect.size.x - 9.).max(1.) / tw).min(1.) as f32;
            self.draw_readout.draw_abs(cx, rect.pos + dvec2(7., 1.), value);
            self.draw_readout.text_style.font_size = size;
            self.meter_texts[i] = Some(text);
            return;
        }
        let (disabled, latest) = preview_frame(state, i, now);
        let Some(latest) = latest else {
            if self.preview.last_draw.is_some() {
                self.clear_channel(i);
                self.preview = Preview { channel: Some(channel), ..Default::default() };
            }
            self.draw_rect.color = self.surface_color;
            self.draw_rect.draw_abs(cx, rect);
            if disabled {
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
            let math = state.math(channel);
            if math.enabled { self.math_plot(cx, rect, pixel, i, math, &frames, false, true, false); }
            else { self.phase_plot(cx, rect, pixel, i, axes, &frames, false, true, false); }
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
        let meter = if preset == Preset::Meter { MeterTrend::read(&state.meter_history[i], now, &mut self.trend_bins[i]) } else { None };
        if self.preview.last_draw.replace(now).is_some_and(|t| now.duration_since(t) > Duration::from_secs(3)) {
            self.clear_channel(i);
        }
        let color = self.channel_colors(channel).0;
        if let Preset::Wave(mode) = preset {
            if mode.is_spectrum() {
                if let Some(spectrum) = spectrum {
                    self.spectrum_plot(cx, rect, pixel, mode, depth, Some(&frame), Some(&spectrum), "", channel, "", false, false, Default::default());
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
            if let Some(meter) = meter { self.trend_bins[i] = meter.bins; }
            let (value, _) = crate::dc_readout(Some(&frame));
            self.draw_text.draw_abs(cx, rect.pos + dvec2(3.0, 1.0), rewrite(&mut self.line_text, crate::OrDash(value)));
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
                let pixel = pixel.max(rect.size.x / 96.0).max(rect.size.y / 32.0);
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

struct PreviewTile {
    widget: WidgetRef,
    spectrum: bool,
    pending: bool,
    visible: bool,
    valid: bool,
    image: Option<RenderTarget>,
}

// Keep the previews outside settings_contents so refreshing one never
// invalidates the sheet. Each slot still belongs to the scrolling layout.
#[derive(Script, ScriptHook, Widget)]
pub struct DsoPreviewLayer {
    #[uid] uid: WidgetUid,
    #[walk] walk: Walk,
    #[redraw] #[rust] area: Area,
    #[live] draw_image: DrawColor,
    #[rust] tiles: Vec<PreviewTile>,
    #[rust] next: usize,
    #[rust] drawing: Option<u64>,
    #[rust] channel: Option<Channel>,
    #[rust] record: Option<crate::WaveformRecord>,
    #[rust] spectrum: Option<u64>,
    #[rust] disabled: bool,
    #[rust] active: bool,
    /// The first text of a page can lack glyphs still on their way to the atlas.
    #[rust] again: bool,
}

impl DsoPreviewLayer {
    pub(crate) fn bind(&mut self, tiles: &[WidgetRef]) {
        if self.tiles.iter().map(|t| &t.widget).eq(tiles) { return; }
        self.tiles = tiles.iter().filter_map(|widget| {
            let mut plot = widget.borrow_mut::<DsoPlot>()?;
            plot.detached_preview = true;
            let spectrum = matches!(preview_preset(plot.preview_kind), Some(Preset::Wave(mode)) if mode.is_spectrum());
            Some(PreviewTile { widget: widget.clone(), spectrum, pending: true, visible: false, valid: false, image: None })
        }).collect();
        self.active = false;
        self.channel = None;
        self.next = 0;
    }

    pub(crate) fn prewarm_shader(&mut self, cx: &mut Cx, index: usize) -> bool {
        if index == 0 {
            self.draw_image.draw_vars.ensure_compiled(cx);
            return true;
        }
        let Some(mut plot) = self.tiles.first().and_then(|tile| tile.widget.borrow_mut::<DsoPlot>()) else { return false; };
        let vars = match index {
            1 => &mut plot.draw_rect.draw_vars,
            2 => &mut plot.draw_text.draw_vars,
            3 => &mut plot.draw_readout.draw_vars,
            4 => &mut plot.draw_meter_stroke.draw_vars,
            5 => &mut plot.draw_fading_stroke.draw_vars,
            6 => &mut plot.draw_phosphor.draw_vars,
            7 => &mut plot.draw_waterfall.draw_vars,
            8 => &mut plot.draw_panel_surface.draw_vars,
            9 => &mut plot.draw_spectrum.draw_vars,
            10 => &mut plot.draw_spectrogram.draw_vars,
            11 => &mut plot.draw_fft_flyout.draw_vars,
            12 => &mut plot.draw_phase_stroke.draw_vars,
            13 => &mut plot.draw_phosphor_sweep.draw_vars,
            14 => &mut plot.draw_fft_panel.draw_vars,
            15 => &mut plot.draw_gizmo.draw_vars,
            16 => &mut plot.draw_meter_key.draw_vars,
            17 => &mut plot.draw_meter_label.draw_vars,
            _ => return false,
        };
        vars.ensure_compiled(cx);
        true
    }

    pub(crate) fn sync(&mut self, cx: &Cx, active: bool, channel: Channel, phase: f32, dirty: bool) -> bool {
        let changed = self.active != active;
        self.active = active;
        if !active { return changed; }
        let Some(state) = cx.get_global_ref::<Instrument>() else { return changed; };
        let (disabled, latest) = preview_frame(state, channel.index(), Instant::now());
        let record = latest.map(|f| f.waveform_record());
        let spectrum = latest.and_then(|f| state.spectrum_for(f)).map(|s| s.result_id);
        let switched = self.channel != Some(channel);
        let reset = switched || disabled != self.disabled || record.is_some() != self.record.is_some();
        let again = std::mem::replace(&mut self.again, changed || reset);
        let mut redraw = changed || reset || again || self.draw_image.color.w != phase;
        self.draw_image.color.w = phase;
        for tile in &mut self.tiles {
            if switched {
                if let Some(mut plot) = tile.widget.borrow_mut::<DsoPlot>() { plot.set_preview_channel(channel); }
            }
            if reset { tile.valid = false; }
            tile.pending |= changed || reset || again || dirty || if tile.spectrum { spectrum != self.spectrum } else { record != self.record };
            redraw |= tile.pending && tile.visible;
            // A scroll can redraw the sheet without redrawing this sibling
            // layer, even while the instrument is stopped.
            if !redraw && tile.widget.borrow::<DsoPlot>().is_some_and(|p| p.preview.moved) { redraw = true; }
        }
        self.channel = Some(channel);
        self.disabled = disabled;
        self.record = record;
        self.spectrum = spectrum;
        redraw
    }
}

impl Widget for DsoPreviewLayer {
    fn handle_event(&mut self, _cx: &mut Cx, _event: &Event, _scope: &mut Scope) {}
    fn draw_walk(&mut self, cx: &mut Cx2d, _scope: &mut Scope, walk: Walk) -> DrawStep {
        cx.walk_turtle_with_area(&mut self.area, walk);
        if !self.active { return DrawStep::done(); }
        // Even parent redraws composite every cached image. Advance the
        // round only past actual refreshes, skipping clean or clipped tiles.
        let frame = cx.drawing_id();
        let mut budget = if self.drawing.replace(frame) == Some(frame) { 0 } else { 2 };
        let start = self.next;
        let count = self.tiles.len();
        for offset in 0..count {
            let i = (start + offset) % count;
            let tile = &mut self.tiles[i];
            tile.visible = false;
            let Some(mut plot) = tile.widget.borrow_mut::<DsoPlot>() else { continue; };
            plot.preview.moved = false;
            let Some((rect, clip)) = plot.preview_slot else { continue; };
            if rect.size.x < 4.0 || rect.size.y < 4.0 || clip.size.x <= 0.0 || clip.size.y <= 0.0 || !rect.intersects(clip) {
                continue;
            }
            tile.visible = true;
            let size = (rect.size.x.round() as u32, rect.size.y.round() as u32);
            tile.pending |= tile.image.as_ref().is_none_or(|image| image.size() != size);
            let refresh = budget > 0 && tile.pending;
            if refresh {
                let image = tile.image.get_or_insert_with(|| RenderTarget::new(cx, "DSO preview"));
                image.ensure_kept(cx, size, RenderTargetFormat::Bgra8);
                // Clock-driven shaders must also stay frozen between updates.
                image.pass.set_own_time(cx, Some(0.0));
                image.begin(cx, Vec4f::default());
                plot.draw_preview(cx, rectangle(0.0, 0.0, f64::from(size.0), f64::from(size.1)));
                image.end(cx);
                tile.pending = false;
                tile.valid = true;
                budget -= 1;
                self.next = (i + 1) % count;
            }
            if let Some(image) = tile.image.as_ref().filter(|_| tile.valid) {
                if !refresh { cx.make_child_pass(&image.pass); }
                cx.push_clip_rect(clip);
                self.draw_image.draw_vars.set_texture(0, &image.texture);
                self.draw_image.draw_abs(cx, rect);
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
    fn preview_round_robin_drains_dirty_tiles_two_per_frame() {
        let mut cx = Cx::new(Box::new(|_, _| {}));
        let mut state = Instrument::default();
        state.snapshot = Some(Arc::new(crate::capture::Snapshot {
            setup: Default::default(), ethernet_ip: None, trigger: None, status: String::new(),
            frame: None, frames: Default::default(), active_channel: None, channel_enabled: Some([false; 4]),
        }));
        cx.set_global(state);
        let mut layer = cx.with_vm(|vm| {
            makepad_widgets::script_mod(vm);
            crate::plot::script_mod(vm);
            let tile = script_eval!(vm, { use mod.widgets.* DsoPreview{} });
            let tiles: Vec<_> = (0..10).map(|_| WidgetRef::script_from_value(vm, tile)).collect();
            let mut layer = DsoPreviewLayer::script_new_with_default(vm);
            layer.bind(&tiles);
            layer
        });
        let pass = DrawPass::new(&mut cx);
        let mut list = DrawList2d::new(&mut cx);
        let size = dvec2(160.0, 440.0);
        pass.set_size(&mut cx, size);
        let mut update = |visible: usize, dirty: bool| {
            let clip = rectangle(0., 0., size.x, visible as f64 * 44.);
            for (i, tile) in layer.tiles.iter().enumerate() {
                let rect = rectangle(0., i as f64 * 44., size.x, 44.);
                tile.widget.borrow_mut::<DsoPlot>().unwrap().preview_slot = Some((rect, clip));
            }
            layer.sync(&cx, true, Channel::Ch1, 1., dirty);
            let event = DrawEvent::default();
            let mut draw = CxDraw::new(&mut cx, &event);
            let mut cx = Cx2d::new(&mut draw);
            cx.begin_pass(&pass, Some(1.0));
            list.begin_always(&mut cx);
            cx.begin_root_turtle(size, Layout::flow_overlay());
            layer.draw_walk_all(&mut cx, &mut Scope::empty(), Walk::fill());
            cx.end_pass_sized_turtle();
            list.end(&mut cx);
            cx.end_pass(&pass);
            assert!(layer.draw_image.draw_vars.draw_shader_id.is_some());
            layer.tiles.iter().enumerate().filter_map(|(i, tile)| {
                let image = tile.image.as_ref()?;
                assert_eq!(image.size(), (160, 44));
                (cx.draw_lists[image.list.id()].redraw_id == cx.redraw_id).then_some(i)
            }).collect::<Vec<_>>()
        };
        assert_eq!(update(10, true), [0, 1]);
        assert_eq!(update(10, true), [2, 3]);
        assert_eq!(update(10, true), [4, 5]);
        assert_eq!(update(7, false), [0, 6]);
        assert_eq!(update(7, false), [1, 2]);
        assert_eq!(update(7, false), [3]);
        assert!(update(7, false).is_empty());
        assert_eq!(update(10, false), [7, 8]);
        assert_eq!(update(10, false), [9]);
        assert!(update(10, false).is_empty());
    }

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
