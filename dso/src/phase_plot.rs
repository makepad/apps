//! X–Y uses simultaneous calibrated voltage pairs from one hardware acquisition.
use super::*;

fn same_grid(a: (usize, f64, f64), b: (usize, f64, f64)) -> bool {
    let (points, step, origin) = a;
    let (other_points, other_step, other_origin) = b;
    if points != other_points || points < 2 || !step.is_finite() || step <= 0.0 ||
       !other_step.is_finite() || other_step <= 0.0 || !origin.is_finite() || !other_origin.is_finite() {
        return false;
    }
    // Accept only rounding noise at both ends of the record, never a sample shift.
    let tolerance = step.min(other_step) * 1.0e-6;
    (origin - other_origin).abs() <= tolerance &&
        ((origin - other_origin) + (points - 1) as f64 * (step - other_step)).abs() <= tolerance
}

struct Axis<'a> {
    frame: &'a Frame,
    samples: &'a [f32],
    step: f64,
    origin: f64,
}

fn synced_pair(channels: [Channel; 2], frames: &[Option<Arc<Frame>>; 4]) -> Result<[Axis<'_>; 2], &'static str> {
    let [x, y] = channels.map(|c| frames[c.index()].as_deref());
    let (Some(x), Some(y)) = (x, y) else { return Err("Waiting for both inputs"); };
    if x.channel != channels[0] || y.channel != channels[1] || x.channel == y.channel ||
        x.hardware_frames != y.hardware_frames || x.sequence != y.sequence {
        return Err("Waiting for a shared acquisition");
    }
    if [x, y].iter().any(|f| !f.volts_per_div.is_finite() || f.volts_per_div <= 0.0 || !f.offset_volts.is_finite()) {
        return Err("Waiting for voltage calibration");
    }
    let axis = |frame, samples, step, origin| Axis {frame, samples, step, origin};
    let pair = if x.timed_samples == Some(true) && y.timed_samples == Some(true) {
        [x, y].map(|f|axis(f, f.samples.as_slice(), f.x_increment, f.x_origin))
    } else if let (Some(a), Some(b)) = (x.phase_raw.as_ref(), y.phase_raw.as_ref()) {
        [axis(x,&a.samples,a.x_increment,a.x_origin),axis(y,&b.samples,b.x_increment,b.x_origin)]
    } else {
        return Err("Time-aligned samples unavailable");
    };
    let grid = |a: &Axis| (a.samples.len(), a.step, a.origin);
    if !same_grid(grid(&pair[0]), grid(&pair[1])) { return Err("Sample times differ"); }
    Ok(pair)
}

// Clip in normalized coordinates before creating GPU instance bounds. A scope
// showing a few mV/div can have large out-of-range transients.
fn clip_segment(a: Vec2d, b: Vec2d) -> Option<(Vec2d, Vec2d)> {
    if !a.x.is_finite() || !a.y.is_finite() || !b.x.is_finite() || !b.y.is_finite() { return None; }
    if a.x.min(b.x) >= 0.0 && a.x.max(b.x) <= 1.0 && a.y.min(b.y) >= 0.0 && a.y.max(b.y) <= 1.0 {
        return Some((a, b));
    }
    let d = b - a;
    let (mut lo, mut hi) = (0.0_f64, 1.0_f64);
    for (origin, delta) in [(a.x, d.x), (a.y, d.y)] {
        if delta == 0.0 {
            if !(0.0..=1.0).contains(&origin) { return None; }
        } else {
            let start = -origin / delta;
            let end = (1.0 - origin) / delta;
            lo = lo.max(start.min(end));
            hi = hi.min(start.max(end));
            if lo > hi { return None; }
        }
    }
    Some((a + d * lo, a + d * hi))
}

pub(super) struct PhaseRecord {
    texture: Texture,
    geometry: GeometryId,
    capacity: usize,
    selected: usize,
    sources: [std::sync::Weak<Frame>; 2],
    visible: usize,
}

impl PhaseRecord {
    fn new(cx: &mut Cx, capacity: usize) -> Self {
        let (width, height) = Self::size(capacity);
        let texture = Texture::new_with_format(cx, TextureFormat::VecRGBAf32 {
            width, height, data: Some(vec![0.0; capacity * 4]), updated: TextureUpdated::Full,
        });
        // Position is the segment number and one of four corners of its AA stroke.
        let key = LiveId::from_num(id!(dso_phase_segments).0, capacity as u64);
        let geometry = cx.shared_geometry(key, |cx| {
            let mut vertices = Vec::with_capacity(8 * capacity);
            let mut indices = Vec::with_capacity(6 * capacity);
            for segment in 0..capacity {
                for corner in 0..4 { vertices.extend_from_slice(&[segment as f32, corner as f32]); }
                let i = 4 * segment as u32;
                indices.extend_from_slice(&[i, i + 1, i + 2, i + 2, i + 1, i + 3]);
            }
            let geometry = Geometry::new(cx);
            geometry.update(cx, indices, vertices);
            geometry
        });
        Self { texture, geometry, capacity, selected: 0, sources: Default::default(), visible: 0 }
    }

    fn size(capacity: usize) -> (usize, usize) {
        let width = capacity.min(256);
        (width, capacity / width)
    }
}

fn write_segments(axes: &[Axis<'_>; 2], segments: usize, texels: &mut [f32]) -> usize {
    let [x, y] = axes;
    let x_span = 10.0 * x.frame.volts_per_div;
    let y_span = 8.0 * y.frame.volts_per_div;
    let position = |i: usize| dvec2(
        0.5 + (f64::from(x.samples[i]) + x.frame.offset_volts) / x_span,
        0.5 - (f64::from(y.samples[i]) + y.frame.offset_volts) / y_span);
    let n = x.samples.len() - 1;
    let mut visible = 0;
    let mut last = (0, position(0));
    for j in 0..segments {
        // Each segment joins adjacent original samples, including when a preview selects a subset.
        let i = if segments == n { j } else { ((j as u64 * n as u64) / segments as u64) as usize };
        let a = if i == last.0 { last.1 } else { position(i) };
        last = (i + 1, position(i + 1));
        if let Some((a, b)) = clip_segment(a, last.1) {
            let segment = [a.x as f32, a.y as f32, b.x as f32, b.y as f32];
            // A stationary ADC run lights a single spot at maximum dwell.
            if a == b && visible != 0 && texels[4*visible-4..4*visible] == segment { continue; }
            texels[4*visible..4*visible+4].copy_from_slice(&segment);
            visible += 1;
        }
    }
    visible
}

impl DsoPlot {
    pub(super) fn phase_plot(&mut self, cx: &mut Cx2d, plot: Rect, pixel: f64, pane: usize, axes: [Channel; 2],
        frames: &[Option<Arc<Frame>>; 4], overlays: bool, preview: bool, at_origin: bool) {
        self.grid(cx, plot, pixel);
        self.draw_rect.end_many_instances(cx);
        let [horizontal, vertical] = axes;
        let (x_ch, y_ch) = (horizontal.number(), vertical.number());
        let inset = if at_origin && cfg!(target_os = "macos") && plot.size.x > 300. { 86. } else { 7. };
        let pair = match synced_pair(axes, frames) {
            Ok(pair) => pair,
            Err(message) => {
            let label = if preview { rewrite(&mut self.line_text, format_args!("CH{x_ch} × CH{y_ch}")) }
                        else { rewrite(&mut self.line_text, format_args!("Stereo X–Y   X CH{x_ch}  ·  Y CH{y_ch}")) };
            self.draw_text.draw_abs(cx, plot.pos + dvec2(if preview { 3. } else { inset }, 6.), label);
            if !preview { self.draw_text.draw_abs(cx, plot.pos + dvec2(inset, 24.), message); }
                return;
            }
        };

        let [x, y] = &pair;
        let n = x.samples.len() - 1;
        // Every segment joins adjacent, real sample pairs. On long records
        // spread the bounded work across the whole acquisition without joining
        // points across skipped intervals or drawing a fabricated chord.
        let cap = if preview { 480 } else { ((plot.size.x + plot.size.y) / pixel * 5.).clamp(1024., 24576.) as usize };
        let segments = n.min(cap);
        let mut ink = self.waveform_colors(vertical).0;
        ink.w = if preview { 0.95 } else { 0.82 };
        let core = self.beam_core(ink);
        let paper = self.applied_theme.is_some_and(|theme| theme.is_light());
        let halo = if paper || preview { 0.42 } else { 1.8 };
        let weight = self.line_weight();
        let capacity = segments.next_power_of_two();
        let cache = &mut self.phase_records[pane];
        if cache.as_ref().is_none_or(|record| record.capacity != capacity) {
            *cache = Some(PhaseRecord::new(cx, capacity));
        }
        let record = cache.as_mut().unwrap();
        let (width, height) = PhaseRecord::size(capacity);
        let sources = axes.map(|ch| Arc::downgrade(frames[ch.index()].as_ref().unwrap()));
        if record.selected != segments || !sources.iter().zip(&record.sources).all(|(new, old)| new.ptr_eq(old)) {
            let mut texels = record.texture.take_vec_f32(cx);
            record.visible = write_segments(&pair, segments, &mut texels);
            record.texture.put_back_vec_f32(cx, texels, None);
            record.sources = sources;
            record.selected = segments;
        }
        if record.visible > 0 {
            let draw = &mut self.draw_phase_stroke;
            draw.ink = ink;
            draw.beam = vec4f(core.x, core.y, core.z, halo);
            draw.brush = vec2f((0.5 * weight.max(0.7 * pixel)) as f32, (0.58 * pixel) as f32);
            draw.atlas = vec3f(1.0/width as f32, 1.0/height as f32, record.visible as f32);
            draw.draw_vars.geometry_id = Some(record.geometry);
            draw.draw_vars.set_texture(0, &record.texture);
            draw.draw_abs(cx, plot);
        }
        if preview || !overlays { return; }
        let label = rewrite(&mut self.line_text, format_args!("Stereo X–Y   X CH{x_ch}  {}/div   Y CH{y_ch}  {}/div",
            Quantity::amount(x.frame.volts_per_div, 2, x.frame.unit), Quantity::amount(y.frame.volts_per_div, 2, y.frame.unit)));
        self.draw_text.draw_abs(cx, plot.pos + dvec2(inset, 7.), label);
        if plot.size.y < 125. || plot.size.x < 205. { return; }
        for div in [-3, 0, 3] {
            let text = rewrite(&mut self.line_text, Quantity::amount(f64::from(div) * x.frame.volts_per_div - x.frame.offset_volts, 3, x.frame.unit));
            let px = plot.pos.x + (0.5 + f64::from(div) / 10.) * plot.size.x;
            self.draw_text.draw_abs(cx, dvec2(px + 3., plot.pos.y + plot.size.y - 17.), text);
        }
        for div in [-2, 0, 2] {
            let text = rewrite(&mut self.line_text, Quantity::amount(f64::from(div) * y.frame.volts_per_div - y.frame.offset_volts, 3, y.frame.unit));
            let py = plot.pos.y + (0.5 - f64::from(div) / 8.) * plot.size.y;
            self.draw_text.draw_abs(cx, dvec2(plot.pos.x + 5., py - 14.), text);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn stationary_xy_runs_rasterize_one_spot_per_position() {
        let f = test_waveform(1);
        let samples = [-1., -1., -1., -1., 1., 1., 1.];
        let pair = [(); 2].map(|_| Axis { frame: &f, samples: &samples, step: 1.0, origin: 0.0 });
        let mut output = [0.; 24];
        assert_eq!(write_segments(&pair, samples.len() - 1, &mut output), 3);
        assert_eq!(output[..4], [output[4], output[5], output[4], output[5]]);
        assert_eq!(output[8..12], [output[6], output[7], output[6], output[7]]);
        assert_ne!(output[4], output[6]);
    }

    #[test]
    fn phase_endpoint_upload_preserves_adjacent_pairs_clipping_and_gaps() {
        let f = test_waveform(94);
        let xs = [-1.25, 0.25, 0.25, f32::NAN, -11.0, 11.0, 10.0, -0.5];
        let ys = [-2.0, 2.0, 2.0, 0.0, 0.0, 0.0, 8.0, 0.5];
        let pair = [Axis { frame: &f, samples: &xs, step: 1.0, origin: 0.0 },
            Axis { frame: &f, samples: &ys, step: 1.0, origin: 0.0 }];
        let position = |i: usize| dvec2(0.5 + (f64::from(xs[i]) + f.offset_volts) / (10.0*f.volts_per_div),
            0.5 - (f64::from(ys[i]) + f.offset_volts) / (8.0*f.volts_per_div));
        for count in 1..xs.len() {
            let mut output = vec![f32::NAN; count*4];
            let visible = write_segments(&pair, count, &mut output);
            let expected: Vec<f32> = (0..count).filter_map(|j| {
                let i = j*(xs.len()-1)/count;
                clip_segment(position(i), position(i+1)).map(|(a,b)| [a.x as f32, a.y as f32, b.x as f32, b.y as f32])
            }).flatten().collect();
            assert_eq!(&output[..visible*4], expected);
            assert!(output[visible*4..].iter().all(|v| v.is_nan()));
        }
    }

    #[test]
    fn phase_record_shader_compiles_for_gles_and_metal() {
        let mut cx = Cx::new(Box::new(|_, _| {}));
        let mut plot = cx.with_vm(|vm| {
            makepad_widgets::script_mod(vm);
            super::super::script_mod(vm);
            for code in ["glsl", "metal"] {
                let result = script_eval!(vm, {
                    mod.shader.test_compile_draw_source(mod.draw.DsoPhaseStroke, #(code), false)
                });
                let source = vm.heap().string_with(result, |_heap, text| text.to_owned()).expect("compiled shader source");
                assert!(!source.starts_with("ERRORS:"), "{source}");
                assert!(source.contains("endpoints") && source.contains("stroke_length"), "{source}");
            }
            DsoPlot::script_new_with_default(vm)
        });
        plot.draw_phase_stroke.draw_vars.ensure_compiled(&mut cx);
        let shader = plot.draw_phase_stroke.draw_vars.draw_shader_id.expect("live XY shader");
        assert_eq!(cx.draw_shaders[shader.index].mapping.geometries.total_slots, 2);
    }

    #[test]
    fn phase_requires_one_record_and_two_timed_inputs_or_two_real_raw_pages() {
        let axes = [Channel::Ch1, Channel::Ch2];
        let mut frames: [Option<Arc<Frame>>; 4] = Default::default();
        for ch in axes {
            let mut f = test_waveform(17);
            f.channel = ch;
            f.timed_samples = Some(true);
            frames[ch.index()] = Some(Arc::new(f));
        }
        assert!(synced_pair(axes, &frames).is_ok());
        let y = Arc::get_mut(frames[1].as_mut().unwrap()).unwrap();
        y.sequence += 1;
        assert!(synced_pair(axes, &frames).is_err());
        Arc::get_mut(frames[1].as_mut().unwrap()).unwrap().sequence -= 1;
        for f in frames.iter_mut().flatten() {
            let f = Arc::get_mut(f).unwrap();
            f.timed_samples = Some(false);
            f.phase_raw = Some(Arc::new(crate::capture::PhaseSamples {samples: vec![0.23, -0.94],x_increment: 2e-9,x_origin: -1e-9}));
        }
        let pair = synced_pair(axes, &frames).unwrap();
        assert_eq!(pair[1].samples, [0.23, -0.94]);
        Arc::get_mut(frames[0].as_mut().unwrap()).unwrap().phase_raw = None;
        assert!(synced_pair(axes, &frames).is_err());
    }

    #[test]
    fn timing_requires_equal_sample_count_and_both_ends_to_match() {
        let a = (1024, 1e-6, -5e-4);
        assert!(same_grid(a,a));
        assert!(!same_grid(a,(1023,a.1,a.2)));
        assert!(!same_grid(a,(1024,a.1,a.2 + a.1)));
        assert!(!same_grid(a,(1024,a.1 * 1.00001,a.2)));
        assert!(!same_grid(a,(1024,0.0,a.2)));
    }
    #[test]
    fn phase_segments_clip_across_real_window_and_do_not_project_missing_or_outside_samples() {
        assert_eq!(clip_segment(dvec2(-1., 0.5), dvec2(2., 0.5)), Some((dvec2(0., 0.5),dvec2(1., 0.5))));
        assert!(clip_segment(dvec2(-1., 0.), dvec2(-1., 1.)).is_none());
        assert!(clip_segment(dvec2(f64::NAN, 0.5), dvec2(0.5, 0.5)).is_none());
    }
}
