use crate::{
    audio_meter::{RadarPoint, Reading},
    audio_panel::View,
    Instrument,
};
use makepad_widgets::*;
use std::{
    collections::VecDeque,
    sync::{Arc, Weak},
};

script_mod! {
    use mod.prelude.widgets_internal.*
    set_type_default() do #(DrawRadar::script_shader(vm)){
        ..mod.draw.DrawQuad
        history: texture_2d(float)
        pixel: fn(){
            let p = (self.pos-vec2(0.5))*2.0
            let radius = length(p)
            let age = fract(atan2(-p.x,-p.y)/6.2831853+1.0)
            let norm = (radius-0.235)/0.705
            let sweep = self.history.sample_nearest(vec2(age,0.5)).x
            let aa = 2.0/max(self.rect_size.x,1.0)
            let body = smoothstep(-aa,aa,norm)*(1.0-smoothstep(1.0-aa,1.0+aa,norm))
            let ring = smoothstep(0.01,0.13,fract(norm*12.0))
            let spoke = smoothstep(0.01,0.12,fract(age*60.0))
            let tick = 1.0-smoothstep(0.006,0.015,abs(radius-0.977))
            let mark = 1.0-smoothstep(0.01,0.10,fract(age*60.0))
            let face = mix(#x0b1012,#x101a1c,1.0-smoothstep(0.94,0.95,radius))
            let grid = mix(face,#x263638,body*ring*spoke)
            let cool = mix(#x20ada7,#x87d884,smoothstep(0.00,0.64,norm))
            let ink = mix(cool,#xf6bc59,smoothstep(0.62,0.96,norm))
            let light = body*ring*spoke*(1.0-smoothstep(sweep-aa,sweep+aa,norm))
            return mix(mix(grid,ink,light),#x78918a,tick*mark)
        }
    }
    set_type_default() do #(DrawLevel::script_shader(vm)){
        ..mod.draw.DrawQuad
        levels: vec2(0.0)
        pixel: fn(){
            let v = 1.0-self.pos.y
            let row = smoothstep(0.00,0.16,fract(v*42.0))
            let low = mix(#x20a69f,#x7bd282,smoothstep(0.1,0.81,v))
            let ink = mix(low,#xf5b85f,smoothstep(0.78,0.99,v))
            let value = mix(#x233133,ink,step(v,self.levels.x))
            let bar = mix(#x101819,value,row)
            return mix(bar,#xffdda1,1.0-smoothstep(1.0,2.2,abs(v-self.levels.y)*self.rect_size.y))
        }
    }
    set_type_default() do #(DrawScopeGrid::script_shader(vm)){
        ..mod.draw.DrawQuad
        pixel: fn(){
            let p = abs(2.0*self.pos-1.0)
            let pixel = 2.0/max(1.0,self.rect_size.x)
            let major = min(p.x,p.y)
            let diagonal = min(abs(p.x-p.y),abs(p.x+p.y-1.0))
            let circle = abs(length(p)-0.707)
            let faint = 1.0-smoothstep(pixel,pixel*2.0,min(diagonal,circle))
            return mix(mix(#x10191b,#x2b3c3d,faint),#x48615d,1.0-smoothstep(pixel,pixel*2.0,major))
        }
    }
    mod.widgets.AudioPlot = set_type_default() do #(AudioPlot::register_widget(vm)){
        width: Fill height: Fill
        draw_text +: {text_style: theme.font_regular{font_size: 12}}
        digits +: {text_style: theme.font_code{font_size: 12}}
    }
}
#[derive(Script, ScriptHook)]
#[repr(C)]
struct DrawRadar {
    #[deref]
    draw_super: DrawQuad,
}
#[derive(Script, ScriptHook)]
#[repr(C)]
struct DrawLevel {
    #[deref]
    draw_super: DrawQuad,
    #[live]
    levels: Vec2f,
}
#[derive(Script, ScriptHook)]
#[repr(C)]
struct DrawScopeGrid {
    #[deref]
    draw_super: DrawQuad,
}

const BINS: usize = 240;
fn radial_bins(history: &VecDeque<RadarPoint>, use_lufs: bool) -> Vec<f32> {
    let mut bins = vec![-1.; BINS];
    let Some(last) = history.back() else {
        return bins;
    };
    for p in history {
        let age = last
            .observed_at
            .saturating_duration_since(p.observed_at)
            .as_secs_f64()
            - p.offset_s;
        if !(0.0..60.).contains(&age) {
            continue;
        }
        let value = if use_lufs { p.lufs } else { Some(p.rms_dbfs) };
        if let Some(db) = value {
            let bin = (age * (BINS as f64 / 60.)) as usize;
            bins[bin] = ((db + 60.) / 60.).clamp(0., 1.) as f32;
        }
    }
    bins
}
fn number(value: Option<f64>, digits: usize) -> String {
    match value {
        Some(v) if v.is_finite() => format!("{v:.digits$}").replace('-', "−"),
        Some(f64::NEG_INFINITY) => "−∞".into(),
        _ => "—".into(),
    }
}
fn calibrated(v: Option<f64>) -> f32 {
    v.map_or(-1., |v| ((v + 60.) / 60.).clamp(0., 1.) as f32)
}
fn rect(x: f64, y: f64, w: f64, h: f64) -> Rect {
    Rect {
        pos: dvec2(x, y),
        size: dvec2(w, h),
    }
}
fn text_color() -> Vec4f {
    vec4f(0.89, 0.93, 0.91, 1.)
}
fn muted() -> Vec4f {
    vec4f(0.58, 0.68, 0.66, 1.)
}
fn teal() -> Vec4f {
    vec4f(0.41, 0.86, 0.73, 1.)
}
fn edge() -> Vec4f {
    vec4f(0.16, 0.22, 0.23, 1.)
}

#[derive(Script, ScriptHook, Widget)]
pub struct AudioPlot {
    #[uid]
    uid: WidgetUid,
    #[walk]
    walk: Walk,
    #[area]
    #[rust]
    area: Area,
    #[redraw]
    #[live]
    paint: DrawColor,
    #[live]
    draw_text: DrawText,
    #[live]
    digits: DrawText,
    #[live]
    radar: DrawRadar,
    #[live]
    meter: DrawLevel,
    #[live]
    scope_grid: DrawScopeGrid,
    #[rust]
    texture: Option<Texture>,
    #[rust]
    shown: Weak<Reading>,
}
impl AudioPlot {
    fn fill(&mut self, cx: &mut Cx2d, r: Rect, c: Vec4f) {
        self.paint.color = c;
        self.paint.draw_abs(cx, r);
    }
    fn label(&mut self, cx: &mut Cx2d, x: f64, y: f64, t: &str, size: f32, color: Vec4f) {
        self.draw_text.text_style.font_size = size;
        self.draw_text.color = color;
        self.draw_text.draw_abs(cx, dvec2(x, y), t);
    }
    fn value(
        &mut self,
        cx: &mut Cx2d,
        x: f64,
        y: f64,
        t: &str,
        size: f32,
        color: Vec4f,
        center: bool,
    ) {
        self.digits.text_style.font_size = size;
        self.digits.color = color;
        let width = if center {
            self.digits
                .prepare_single_line_run(cx, t)
                .map_or(0., |run| f64::from(run.width_in_lpxs))
        } else {
            0.
        };
        self.digits.draw_abs(cx, dvec2(x - width * 0.5, y), t);
    }
    fn history(
        &mut self,
        cx: &mut Cx2d,
        r: Rect,
        reading: &Option<Arc<Reading>>,
        bins: Option<Vec<f32>>,
    ) {
        if let Some(bins) = bins {
            if let Some(t) = &self.texture {
                let _old = t.take_vec_f32(cx);
                t.put_back_vec_f32(cx, bins, None);
            } else {
                self.texture = Some(Texture::new_with_format(
                    cx,
                    TextureFormat::VecRf32 {
                        width: BINS,
                        height: 1,
                        data: Some(bins),
                        updated: TextureUpdated::Full,
                    },
                ));
            }
            self.shown = reading.as_ref().map(Arc::downgrade).unwrap_or_default();
        }
        let Some(tex) = &self.texture else { return };
        self.radar.draw_vars.set_texture(0, tex);
        self.radar.draw_abs(cx, r);
        let c = r.pos + r.size * 0.5;
        self.value(cx, c.x, c.y - 9., "60 s", 12., muted(), true);
        self.value(cx, c.x, r.pos.y - 16., "0 s", 10., muted(), true);
        self.value(cx, c.x, r.pos.y + r.size.y + 1., "30 s", 10., muted(), true);
        self.value(cx, r.pos.x + 13., c.y - 7., "15", 9., text_color(), true);
        self.value(
            cx,
            r.pos.x + r.size.x - 13.,
            c.y - 7.,
            "45",
            9.,
            text_color(),
            true,
        );
    }
    fn bands(&mut self, cx: &mut Cx2d, r: Rect, read: Option<&Reading>) {
        let map = |f: f64| r.pos.x + r.size.x * (f / 20.).log10() / 3.;
        self.fill(cx, r, vec4f(0.063, 0.098, 0.104, 1.));
        for db in [0, -20, -40, -60] {
            let y = r.pos.y - r.size.y * f64::from(db) / 60.;
            self.fill(cx, rect(r.pos.x, y, r.size.x, 1.), edge());
        }
        for (f, name) in [(20., "20"), (100., "100"), (1000., "1k"), (10000., "10k")] {
            let x = map(f);
            self.fill(cx, rect(x, r.pos.y, 1., r.size.y), edge());
            self.value(cx, x, r.pos.y + r.size.y + 4., name, 10., muted(), false);
        }
        self.paint.begin_many_instances(cx);
        if let Some(read) = read {
            for band in &read.bands {
                let Some(db) = band.dbfs else { continue };
                let l = map((band.hz / 2_f64.powf(1. / 6.)).max(20.));
                let h = map((band.hz * 2_f64.powf(1. / 6.)).min(20000.));
                let height = f64::from(calibrated(Some(db))) * r.size.y;
                if h > l && height > 0. {
                    self.fill(
                        cx,
                        rect(l, r.pos.y + r.size.y - height, (h - l - 1.).max(1.), height),
                        teal(),
                    );
                }
            }
        }
        self.paint.end_many_instances(cx);
        self.value(cx, r.pos.x + 3., r.pos.y + 2., "0", 10., muted(), false);
        self.value(
            cx,
            r.pos.x + 3.,
            r.pos.y + r.size.y - 15.,
            "−60",
            10.,
            muted(),
            false,
        );
    }
    fn phase(&mut self, cx: &mut Cx2d, r: Rect, read: Option<&Reading>) {
        self.scope_grid.draw_abs(cx, r);
        let c = r.pos + r.size * 0.5;
        self.paint.begin_many_instances(cx);
        if let Some(read) = read {
            for &[l, rgt] in &read.phase {
                let (mid, side) = ((l + rgt) * 0.5, (rgt - l) * 0.5);
                if mid.abs() <= 1. && side.abs() <= 1. {
                    self.fill(
                        cx,
                        rect(
                            c.x + f64::from(side) * r.size.x * 0.49 - 1.,
                            c.y - f64::from(mid) * r.size.y * 0.49 - 1.,
                            2.,
                            2.,
                        ),
                        teal(),
                    );
                }
            }
        }
        self.paint.end_many_instances(cx);
        self.value(cx, c.x, r.pos.y - 16., "M", 10., muted(), true);
        self.value(
            cx,
            r.pos.x + r.size.x - 11.,
            c.y + 3.,
            "S",
            10.,
            muted(),
            false,
        );
    }
}
impl Widget for AudioPlot {
    fn handle_event(&mut self, _cx: &mut Cx, _e: &Event, _s: &mut Scope) {}
    fn draw_walk(&mut self, cx: &mut Cx2d, _s: &mut Scope, walk: Walk) -> DrawStep {
        let r = cx.walk_turtle_with_area(&mut self.area, walk);
        let Some(state) = cx.get_global_ref::<Instrument>() else {
            return DrawStep::done();
        };
        if !state.audio.open || state.audio.help || r.size.x < 370. || r.size.y < 170. {
            return DrawStep::done();
        }
        let a = &state.audio;
        let view = a.view;
        let reading = a.worker.latest.clone();
        let lufs = reading.as_ref().is_some_and(|v| v.momentary_lufs.is_some());
        let key = reading.as_ref().map(Arc::downgrade).unwrap_or_default();
        let projection = (view == View::Radar
            && (self.texture.is_none() || !self.shown.ptr_eq(&key)))
        .then(|| {
            if reading.is_some() {
                radial_bins(&a.worker.history, lufs)
            } else {
                vec![-1.; BINS]
            }
        });
        let read = reading.as_deref();
        let (x, y, w, h) = (r.pos.x, r.pos.y, r.size.x, r.size.y);
        let compact = w < 760.;
        let pad = if compact { 14. } else { 24. };
        let divider1 = x + w * 0.484;
        let divider2 = x + w * 0.787;
        let center = divider1 + pad;
        let right = divider2 + pad;
        let foot = y + h - 69.;
        let top = y + 15.;
        let body_top = top + 47.;
        let body_h = foot - body_top - 19.;
        self.fill(cx, rect(x + pad, y, w - 2. * pad, 1.), edge());
        self.fill(cx, rect(divider1, y + 12., 1., foot - y - 25.), edge());
        self.fill(cx, rect(divider2, y + 12., 1., foot - y - 25.), edge());
        let title = match view {
            View::Radar => {
                if lufs {
                    "Loudness history"
                } else {
                    "Level history"
                }
            }
            View::Rta => "Real-time spectrum",
            View::Stereo => "Stereo phase",
        };
        self.label(
            cx,
            x + pad,
            top,
            title,
            if compact { 18. } else { 22. },
            text_color(),
        );
        let info = match view {
            View::Radar => {
                if lufs {
                    "Momentary LUFS  ·  60 s before latest"
                } else {
                    "RMS dBFS  ·  60 s before latest"
                }
            }
            View::Rta => "⅓ octave  ·  stereo RMS dBFS",
            View::Stereo => "Mid vertically  ·  side horizontally",
        };
        self.label(
            cx,
            x + pad,
            top + 28.,
            info,
            if compact { 10. } else { 12. },
            muted(),
        );
        let left_w = divider1 - x - 2. * pad;
        let d = left_w.min(body_h - 24.).max(40.);
        let diagram = rect(
            x + pad + (left_w - d) * 0.5,
            body_top + (body_h - d) * 0.5 + 4.,
            d,
            d,
        );
        match view {
            View::Radar => self.history(cx, diagram, &reading, projection),
            View::Stereo => self.phase(cx, diagram, read),
            View::Rta => self.bands(
                cx,
                rect(x + pad, body_top + 12., left_w, body_h - 22.),
                read,
            ),
        }
        let primary = if lufs {
            read.and_then(|v| v.momentary_lufs)
        } else {
            read.map(|v| {
                10. * ((10f64.powf(v.rms_dbfs[0] / 10.) + 10f64.powf(v.rms_dbfs[1] / 10.)) * 0.5)
                    .log10()
            })
        };
        self.label(
            cx,
            center,
            top,
            if lufs { "Momentary" } else { "Stereo RMS" },
            if compact { 16. } else { 20. },
            text_color(),
        );
        self.value(
            cx,
            center,
            top + 30.,
            &number(primary, 1),
            if compact { 34. } else { 48. },
            teal(),
            false,
        );
        self.label(
            cx,
            center,
            top + if compact { 78. } else { 95. },
            if lufs { "LUFS M" } else { "dBFS RMS" },
            12.,
            muted(),
        );
        let tp = read.and_then(|v| Some(v.true_peak_dbtp[0]?.max(v.true_peak_dbtp[1]?)));
        let rows = [
            ("Short-term", "LUFS S", read.and_then(|v| v.short_term_lufs)),
            ("Integrated", "LUFS I", read.and_then(|v| v.integrated_lufs)),
            (
                if tp.is_some() {
                    "True peak"
                } else {
                    "Sample peak"
                },
                if tp.is_some() { "dBTP" } else { "dBFS" },
                tp.or_else(|| read.map(|v| v.peak_dbfs[0].max(v.peak_dbfs[1]))),
            ),
        ];
        let start = top + if compact { 109. } else { 137. };
        let stride = ((foot - start - 8.) / 3.).clamp(36., 72.);
        for (i, (name, unit, n)) in rows.into_iter().enumerate() {
            let yy = start + i as f64 * stride;
            self.fill(
                cx,
                rect(center, yy - 3., (divider2 - center - pad).max(10.), 1.),
                edge(),
            );
            self.label(cx, center, yy + 1., name, 11., muted());
            self.value(
                cx,
                center,
                yy + 17.,
                &format!("{}  {}", number(n, 1), unit),
                if compact { 14. } else { 17. },
                text_color(),
                false,
            );
        }
        self.label(
            cx,
            right,
            top,
            "L / R levels",
            if compact { 15. } else { 19. },
            text_color(),
        );
        self.label(
            cx,
            right,
            top + 26.,
            if tp.is_some() {
                "RMS + true peak"
            } else {
                "RMS + peak"
            },
            if compact { 10. } else { 12. },
            muted(),
        );
        let meters_w = x + w - pad - right;
        let bar_w = ((meters_w - 28.) / 2. - 4.).clamp(13., 36.);
        let meter_x = right + meters_w - 2. * bar_w - 6.;
        let meter_y = body_top + 5.;
        let meter_h = body_h - 34.;
        for db in [0, -6, -12, -24, -36, -48, -60] {
            let yy = meter_y + meter_h * f64::from(-db) / 60.;
            self.value(
                cx,
                meter_x - 25.,
                yy - 7.,
                &db.to_string(),
                9.,
                muted(),
                false,
            );
        }
        for (i, letter) in ["L", "R"].into_iter().enumerate() {
            let xx = meter_x + i as f64 * (bar_w + 6.);
            let peak = read.map(|v| {
                if tp.is_some() {
                    v.true_peak_dbtp[i].unwrap_or(v.peak_dbfs[i])
                } else {
                    v.peak_dbfs[i]
                }
            });
            self.meter.levels = vec2f(calibrated(read.map(|v| v.rms_dbfs[i])), calibrated(peak));
            self.meter.draw_abs(cx, rect(xx, meter_y, bar_w, meter_h));
            self.value(
                cx,
                xx + bar_w * 0.5,
                meter_y + meter_h + 4.,
                letter,
                12.,
                text_color(),
                true,
            );
            self.value(
                cx,
                xx + bar_w * 0.5,
                meter_y + meter_h + 20.,
                &number(peak, 1),
                if compact { 9. } else { 11. },
                muted(),
                true,
            );
        }
        self.fill(cx, rect(x + pad, foot, w - 2. * pad, 1.), edge());
        self.label(cx, x + pad, foot + 8., "Correlation", 13., text_color());
        let corr = read.and_then(|v| v.correlation);
        self.value(
            cx,
            x + pad + 104.,
            foot + 8.,
            &number(corr, 2),
            13.,
            teal(),
            false,
        );
        let lx = x + pad + 11.;
        let rw = divider1 - lx - pad - 8.;
        let bar_y = foot + 37.;
        self.fill(cx, rect(lx, bar_y, rw, 3.), edge());
        self.fill(cx, rect(lx + rw * 0.5, bar_y - 2., 1., 7.), muted());
        if let Some(v) = corr {
            let p = lx + rw * ((v + 1.) * 0.5).clamp(0., 1.);
            self.fill(cx, rect(p - 2., bar_y - 4., 4., 11.), teal());
        }
        for (f, t) in [(0., "−1"), (0.5, "0"), (1., "+1")] {
            self.value(cx, lx + rw * f, foot + 46., t, 10., muted(), true);
        }
        self.label(cx, center, foot + 8., "Mono fold-down", 13., text_color());
        self.value(
            cx,
            center,
            foot + 30.,
            &format!("{} dB", number(read.and_then(|v| v.mono_delta_db), 1)),
            18.,
            text_color(),
            false,
        );
        DrawStep::done()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::Instant;
    use std::time::Duration;

    #[test]
    fn radar_leaves_unsampled_age_sectors_empty_and_keeps_lufs_and_rms_distinct() {
        let end = Instant::now();
        let point = |record, stamp, offset_s, lufs, rms_dbfs| RadarPoint {
            record,
            observed_at: stamp,
            offset_s,
            lufs,
            rms_dbfs,
            gap_before: true,
        };
        let history = VecDeque::from([
            point(1, end - Duration::from_secs(20), -0.5, Some(-30.), -36.),
            point(2, end, 0., None, -12.),
        ]);
        let rms = radial_bins(&history, false);
        assert_eq!(rms.iter().filter(|v| **v >= 0.).count(), 2);
        assert_eq!((rms[82], rms[0]), (0.4, 0.8));
        let loudness = radial_bins(&history, true);
        assert_eq!(loudness.iter().filter(|v| **v >= 0.).count(), 1);
        assert_eq!((loudness[82], loudness[0]), (0.5, -1.));
    }
}
