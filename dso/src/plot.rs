//! Calibrated 10 × 8 graticule. One batched column retains the extrema of
//! every ADC sample landing in that physical pixel. Sparse records interpolate
//! their adjacent samples, without extending the trace beyond the acquisition.
use crate::WaveformRecord;
use crate::{amount, capture::{Channel, Coupling, Frame, TriggerSource, TriggerStatus, TriggerSweep}, seconds, ChannelLayout, Instrument, Preset, RenderMode, SwipeSet, CHANNELS};
use makepad_widgets::{event::{DigitId, ScrollEvent, ScrollPhase}, *};
use crate::host::Instant;
use crate::pane_overlays::{member_preset, PaneOverlay};
use std::sync::Arc;
#[path = "spectrum_plot.rs"]
mod spectrum_plot;
#[path = "raw_plot.rs"]
mod raw_plot;
pub(crate) use raw_plot::OVERVIEW_HEIGHT;
#[path = "phosphor_plot.rs"]
mod phosphor_plot;
use phosphor_plot::{FrontStroke, PhosphorHistory};
#[path = "wave_stroke.rs"]
mod wave_stroke;
use wave_stroke::{trace_columns, TraceRecord};
use spectrum_plot::SpectrumHistory;
#[path = "phase_plot.rs"]
mod phase_plot;
#[path = "math_plot.rs"]
mod math_plot;
#[path = "overlay_plot.rs"]
mod overlay_plot;
use overlay_plot::{Entry, LogicLanes, SharedLogic};
pub(crate) use math_plot::{math_text, MathViews, MATH_OPS};
#[path = "meter_plot.rs"]
mod meter_plot;
use meter_plot::MeterTrend;
#[path = "preview_plot.rs"]
mod preview_plot;
use preview_plot::Preview;
pub(crate) use preview_plot::DsoPreviewLayer;
#[path = "axis_navigation.rs"]
mod axis_navigation;
#[path = "surface_plot.rs"]
mod surface_plot;
use surface_plot::PanelSurface;
#[path = "cursor_plot.rs"]
mod cursor_plot;
pub(crate) use cursor_plot::Cursors;
use cursor_plot::{CursorDrag, CursorOverlay};
#[path = "desktop_plot.rs"]
mod desktop_plot;
use desktop_plot::{BenchDrag, BenchView};

script_mod! {
    use mod.prelude.widgets_internal.*

    // Explicit half precision for colour math: colours and blend weights are `f16`/`vec3h`;
    // positions, distances, texture coordinates, counters, time and thresholds stay f32.
    let HalfInk = {
        half3: fn(v: vec3) -> vec3h { return vec3h(f16(v.x), f16(v.y), f16(v.z)) }
        widen: fn(rgb: vec3h, alpha: f16) -> vec4 { return vec4(f32(rgb.x), f32(rgb.y), f32(rgb.z), f32(alpha)) }
    }

    // Settings' convex tab profile, drawn directly over the meter pane.
    set_type_default() do #(DrawMeterKey::script_shader(vm)){
        ..mod.draw.DrawQuad,
        ..HalfInk
        glass: #x3e2d51 accent: #xe383e8 state: vec2(0.0)
        pixel: fn() {
            let half = max(self.rect_size * 0.5 - vec2(1.3), vec2(1.0))
            let p = (self.pos - vec2(0.5)) * self.rect_size
            let r = min(13.0, min(half.x, half.y))
            let q = abs(p) - half + vec2(r)
            let corner = max(q, vec2(0.0))
            let length_corner = length(corner)
            let sd = length_corner + min(max(q.x, q.y), 0.0) - r
            let normal = sign(p) * corner / max(length_corner, 0.001)
            let inside = max(0.0, -sd)
            let bevel = 1.0 - smoothstep(0.0, 6.8, inside)
            let lit = max(0.0, dot(normal, vec2(-0.46, -0.88)))
            let far = max(0.0, dot(normal, vec2(0.33, 0.94)))
            let across = 2.0 * self.pos.x - 1.0
            let sky = 1.0 - smoothstep(0.03, 0.43, self.pos.y + 0.19 * across * across)
            let rim = 1.0 - smoothstep(0.12, 1.55, inside)
            let caustic = far * (1.0 - smoothstep(0.25, 2.25, abs(inside - 2.7)))
            let active = self.state.x
            let accent = self.half3(self.accent.rgb)
            let prism = mix(mix(vec3h(0.53h, 0.89h, 0.98h), vec3h(0.80h, 0.65h, 1.0h), f16(smoothstep(0.0, 0.54, self.pos.x))),
                vec3h(1.0h, 0.65h, 0.78h), f16(smoothstep(0.45, 1.0, self.pos.x)))
            let highlight = mix(mix(accent, vec3h(1.0h), 0.58h), prism, f16(self.state.y))
            let body = self.half3(self.glass.rgb) * 0.70h + accent * f16(0.035 + 0.26 * active)
            let crown = mix(body, highlight, f16(sky * 0.17 + bevel * lit * 0.20))
            let edge = mix(crown, mix(highlight, vec3h(1.0h), 0.45h), f16(rim * (0.16 + 0.61 * lit + 0.20 * active)))
            let face = mix(edge, accent, f16(caustic * (0.28 + 0.47 * active)))
            // A short inset indicator makes the selected function legible in monochrome.
            let marker = vec2(max(abs(p.x) - min(10.0, half.x * 0.18), 0.0), p.y - half.y + 8.0)
            let ink = mix(face, highlight, f16(active * (1.0 - smoothstep(1.0, 2.0, length(marker)))))
            let aa = 0.5 / max(self.draw_pass.dpi_factor, 0.5)
            let alpha = f16((0.94 + 0.06 * rim) * (1.0 - smoothstep(-aa, aa, sd)))
            return self.widen(ink * alpha, alpha)
        }
    }

    mod.draw.DsoStroke = set_type_default() do #(DrawMeterStroke::script_shader(vm)){
        ..mod.draw.DrawQuad
        ink: #xffda85
        segment: vec4(0.0)
        brush: vec2(0.0)
        stroke_length: varying(float)
        // From the plot's near and far edges, negative outside.
        room: varying(vec4f)
        // Past the start, past the end, off the line, and the pen's reach, in widths of its soft edge.
        ends: varying(vec4f)
        // The premultiplied ink of full coverage.
        tone: varying(vec4f)
        place: fn(at: vec2) {
            let soft = 0.5 / max(self.brush.y, 0.0001)
            self.ends = vec4(-self.pos.x, self.pos.x - self.stroke_length, self.pos.y, self.brush.x + self.brush.y) * soft
            self.tone = vec4(self.ink.rgb, 1.0) * (self.ink.a * self.strength())
            let lo = max(self.draw_clip.xy, self.draw_list.view_clip.xy - self.draw_list.view_shift)
            let hi = min(self.draw_clip.zw, self.draw_list.view_clip.zw - self.draw_list.view_shift)
            self.room = vec4(at.x - lo.x, at.y - lo.y, hi.x - at.x, hi.y - at.y)
            let screen = at + self.draw_list.view_shift
            self.world = self.draw_list.view_transform * vec4(screen, self.draw_depth + self.draw_call.zbias, 1.0)
            self.vertex_pos = self.draw_pass.camera_projection * (self.draw_pass.camera_view * self.world)
        }
        // An oriented quad encloses only the stroke and its round caps, even
        // when a steep measured edge crosses the whole height of the graph.
        vertex: fn() {
            let d = self.segment.zw - self.segment.xy
            self.stroke_length = length(d)
            var tangent = vec2(1.0, 0.0)
            if self.stroke_length > 0.0 { tangent = d / self.stroke_length }
            let normal = vec2(-tangent.y, tangent.x)
            let pad = self.brush.x + self.brush.y
            self.pos = vec2(mix(-pad, self.stroke_length + pad, self.geom.pos.x), (2.0 * self.geom.pos.y - 1.0) * pad)
            self.place(self.rect_pos + self.segment.xy + tangent * self.pos.x + normal * self.pos.y)
        }
        strength: fn() -> float { return 1.0 }
        pixel: fn() {
            if min(min(self.room.x, self.room.y), min(self.room.z, self.room.w)) < 0.0 { discard() }
            let ends = self.ends
            let reach = clamp(ends.w - length(vec2(max(max(ends.x, ends.y), 0.0), ends.z)), 0.0, 1.0)
            return self.tone * (reach * reach * (3.0 - 2.0 * reach))
        }
    }
    set_type_default() do #(DrawFadingStroke::script_shader(vm)){
        ..mod.draw.DsoStroke
        excitation: 0.0
        decay: vec2(0.45, 4.5)
        strength: fn() -> float {
            let age = max(0.0, self.draw_pass.time - self.excitation)
            if age >= self.decay.y { return 0.0 }
            return exp2(-age / self.decay.x)
        }
    }

    mod.draw.DsoPhaseStroke = set_type_default() do #(DrawPhaseStroke::script_shader(vm)){
        ..mod.draw.DsoStroke
        endpoints: texture_2d(float)
        // Texel size and the number of visible segments in this record.
        atlas: vec3(1.0, 1.0, 0.0)
        vertex: fn() {
            let index = self.geom.pos.x
            if index >= self.atlas.z {
                self.vertex_pos = vec4(2.0, 2.0, 0.0, 1.0)
                return
            }
            let packed = index * self.atlas.x
            let uv = vec2(fract(packed) + 0.5*self.atlas.x, (floor(packed) + 0.5)*self.atlas.y)
            let s = self.endpoints.sample_nearest(uv)
            let d = (s.zw - s.xy) * self.rect_size
            self.stroke_length = length(d)
            var tangent = vec2(1.0, 0.0)
            if self.stroke_length > 0.0 { tangent = d / self.stroke_length }
            let pad = self.brush.x + self.brush.y
            let row = floor(self.geom.pos.y * 0.5)
            let col = self.geom.pos.y - row * 2.0
            self.pos = vec2(mix(-pad, self.stroke_length + pad, col), (row*2.0 - 1.0)*pad)
            self.place(self.rect_pos + s.xy*self.rect_size + tangent*self.pos.x + vec2(-tangent.y,tangent.x)*self.pos.y)
        }
    }

    set_type_default() do #(DrawPhosphor::script_shader(vm)){
        ..mod.draw.DrawQuad,
        ..HalfInk
        ink: #xffda85
        tail_ink: #xe383e8
        exposure: texture_2d(float)
        hits: texture_2d(float)
        // Number of observed acquisitions, last-only mask, brightness, legend.
        grade: vec4(0.0)
        palette: fn(f: f16) -> vec3h {
            let cold = vec3h(0.18h, 0.48h, 0.98h)
            let middle = vec3h(0.21h, 0.89h, 0.64h)
            let hot = vec3h(1.0h, 0.49h, 0.16h)
            return mix(mix(cold, middle, min(1.0h, f * 2.0h)), hot, max(0.0h, f * 2.0h - 1.0h))
        }
        decay: vec2(0.45, 4.5)
        clock: vec4(0.0)
        uv_window: vec4(0.0, 0.0, 1.0, 1.0)
        uv: varying(vec2f)
        now: varying(float)
        vertex: fn() {
            self.vertex_pos = self.clip_and_transform_vertex(self.rect_pos, self.rect_size)
            self.uv = self.uv_window.xy + self.pos * self.uv_window.zw
            self.now = self.clock.x + (1.0 - self.clock.w) * max(0.0, self.draw_pass.time - self.clock.y)
        }
        pixel: fn() {
            if self.grade.w > 0.0 { return self.widen(self.palette(f16(self.pos.x)), 1.0h) }
            let uv = self.uv
            let stamp = self.exposure.sample_nearest(uv).x
            if stamp <= 0.0 { return vec4(0.0) }
            let age = max(0.0, self.now - stamp)
            var intensity = 0.48
            if self.decay.x > 0.0 {
                intensity = 0.0
                if age < self.decay.y { intensity = exp2(-age / self.decay.x) }
            }
            if stamp == self.clock.z { intensity = 1.0 }
            if self.grade.y > 0.0 && stamp != self.clock.z { return vec4(0.0) }
            if self.grade.x > 0.0 {
                // BGRA8 stores a true unsigned 32-bit hit counter. Each byte
                // is decoded before forming the approximate display ratio.
                let bytes = floor(self.hits.sample_nearest(uv) * 255.0 + 0.5)
                let count = dot(bytes, vec4(65536.0, 256.0, 1.0, 16777216.0))
                let color = self.palette(f16(clamp(count / self.grade.x, 0.0, 1.0)))
                let shade = mix(color, vec3h(1.0h), f16(max(0.0, self.grade.z - 1.0) * 0.55))
                if self.decay.x < 0.0 { intensity = 1.0 }
                let alpha = f16(min(1.0, self.grade.z) * intensity)
                return self.widen(shade * alpha, alpha)
            }
            let alpha = f16(self.ink.a * intensity)
            let color = mix(self.half3(self.tail_ink.rgb), self.half3(self.ink.rgb), f16(intensity * intensity))
            return self.widen(color * alpha, alpha)
        }
    }

    set_type_default() do #(DrawWaterfall::script_shader(vm)){
        ..mod.draw.DrawQuad
        records: texture_2d(float)
        ink: #xffda85
        tail_ink: #xe383e8
        clock: vec4(0.0)
        pair: vec4(0.0)
        format: vec3(0.0)
        style: vec4(0.0)
        domain: varying(vec3f)
        facet: varying(vec4f)
        age_depth: fn(now: float, stamp: float) -> float {
            if stamp == self.clock.z { return 0.0 }
            let age = max(0.0, now - stamp)
            return age / (1.25 + age)
        }
        fetch_record: fn(bin: float, row: float) -> vec4 {
            let u = clamp((bin + 0.5) * self.format.z, 0.5 * self.format.z, 1.0 - 0.5 * self.format.z)
            return self.records.sample_nearest(vec2(u, row), 0.0)
        }
        knot: fn(index: float, row: float) -> vec3 {
            let bin = floor(index * 0.5)
            let rec = self.fetch_record(bin, row)
            return vec3(mix(rec.xy, rec.zw, index - 2.0 * bin), step(0.0, rec.x))
        }
        vertex: fn() {
            let bin = floor(self.geom.pos.x)
            let right = step(0.5, fract(self.geom.pos.x))
            let lane = self.geom.pos.y
            let surface = self.format.y
            let t = lane * surface
            let row = mix(self.pair.x, self.pair.y, t)
            let stamp = mix(self.pair.z, self.pair.w, t)
            let now = self.clock.x + self.clock.w * max(0.0, self.draw_pass.time - self.clock.y)
            let z = self.age_depth(now, stamp)
            let scale = 1.0 / (1.0 + 2.65 * self.format.x * z)
            let pivot = vec2(0.62, 0.015)
            var at = vec2(0.0)
            var valid = 1.0
            var lighting = 0.8
            var offset = vec2(0.0)
            if surface < 0.5 {
                // A true screen-space stroke between consecutive time-ordered
                // extrema. Its antialiasing width is independent of peak slope.
                let a = self.knot(bin, row)
                let b = self.knot(bin + 1.0, row)
                valid = min(a.z, b.z)
                let delta = (b.xy - a.xy) * self.rect_size
                let tangent = delta / max(length(delta), 0.000001)
                let across = vec2(-tangent.y, tangent.x)
                offset = across * (lane - 0.5) * (self.style.w + 1.3 * self.style.z) + tangent * (right - 0.5) * self.style.z
                at = mix(a.xy, b.xy, right)
            } else {
                let rec = self.fetch_record(bin, row)
                valid = step(0.0, rec.x)
                at = mix(rec.xy, rec.zw, right)
                if self.style.x > 0.5 {
                    // Shade from a local slope field at the vertices. Adjacent
                    // triangles interpolate that field across the measured mesh.
                    let left = self.fetch_record(bin - 3.0, row)
                    let other = self.fetch_record(bin + 3.0, row)
                    let near = self.fetch_record(bin, self.pair.x)
                    let far = self.fetch_record(bin, self.pair.y)
                    let dz = self.age_depth(now, self.pair.w) - self.age_depth(now, self.pair.z)
                    let dx_valid = step(0.0, min(left.x, other.x))
                    let sx = dx_valid * (left.y + left.w - other.y - other.w) / max(12.0 * self.format.z, 0.032)
                    let sz = (near.y + near.w - far.y - far.w) / max(2.0 * dz, 0.095)
                    let normal = normalize(vec3(-0.35 * sx, 1.0, -0.52 * sz))
                    lighting = max(0.0, dot(normal, vec3(-0.40, 0.82, 0.41)))
                }
            }
            at = clamp(at, vec2(0.0), vec2(1.0))
            let point = self.rect_pos + self.rect_size * mix(pivot, at, scale) + offset
            let clipped = clamp(clamp(point, self.draw_clip.xy, self.draw_clip.zw) + self.draw_list.view_shift,
                self.draw_list.view_clip.xy, self.draw_list.view_clip.zw)
            self.world = self.draw_list.view_transform * vec4(clipped.x, clipped.y, self.draw_depth + self.draw_call.zbias, 1.0)
            self.vertex_pos = self.draw_pass.camera_projection * (self.draw_pass.camera_view * self.world)
            self.domain = vec3(at.x, 1.0 - at.y, z)
            self.facet = vec4(lane, valid, surface, lighting)
        }
        pixel: fn() {
            if self.facet.y < 0.9999 { return vec4(0.0) }
            let depth = self.domain.z
            let green = mix(self.ink.rgb, self.tail_ink.rgb, smoothstep(0.0, 0.48, depth))
            let color = mix(green, vec3(0.09, 0.38, 0.39), smoothstep(0.29, 0.94, depth))
            if self.facet.z < 0.5 {
                let coverage = 1.0 - smoothstep(0.32, 1.0, abs(2.0 * self.facet.x - 1.0))
                let alpha = self.ink.a * coverage * (0.98 - 0.22 * depth)
                return vec4(color * alpha, alpha)
            }
            var light = self.facet.w
            if self.style.x < 0.5 {
                let n = cross(dFdx(self.domain), dFdy(self.domain))
                let normal = n / max(length(n), 0.00000001)
                light = abs(dot(normal, vec3(-0.40, 0.82, 0.41)))
            }
            let width = max(abs(dFdx(self.facet.x)) + abs(dFdy(self.facet.x)), 0.001)
            let ridge = 1.0 - smoothstep(0.0, min(width * 0.9, 0.32), self.facet.x)
            let shade = 0.53 + 0.34 * light + ridge * (0.045 + 0.07 * self.style.y)
            let alpha = self.ink.a * 0.98
            return vec4(color * shade * alpha, alpha)
        }
    }

    let SpectrumInk = {
        fft_floor: uniform(#x191127)
        fft_low: uniform(#x45356f)
        fft_mid: uniform(#xbd56a3)
        fft_high: uniform(#xffa77b)
        fft_peak: uniform(#xfff4b5)
        fft_color: fn(t: float) -> vec3 {
            let p = mix(self.fft_floor.rgb, self.fft_low.rgb, smoothstep(0.0, 0.37, t))
            let q = mix(p, self.fft_mid.rgb, smoothstep(0.30, 0.66, t))
            let r = mix(q, self.fft_high.rgb, smoothstep(0.60, 0.87, t))
            return mix(r, self.fft_peak.rgb, smoothstep(0.83, 1.0, t))
        }
    }

    set_type_default() do #(DrawSpectrumTrace::script_shader(vm)){
        ..mod.draw.DrawQuad,
        ..SpectrumInk,
        ..HalfInk
        bins: texture_2d(float)
        levels: vec4(0.0)
        style: vec2(0.0)
        tint: vec4(0.0)
        opacity: 1.0
        // Across and down the plot, and the wash under the trace.
        spot: varying(vec3f)
        vertex: fn() {
            self.vertex_pos = self.clip_and_transform_vertex(self.rect_pos, self.rect_size)
            let uv = mix(self.pos, vec2(1.0 - self.pos.y, 1.0 - self.pos.x), self.style.y)
            self.spot = vec3(uv.x, uv.y, 0.17 * (1.0 - 0.55 * uv.y))
        }
        pixel: fn() {
            // Each physical column retains both FFT extrema as well as the
            // sampled left and right edge for a continuous antialiased trace.
            let uv = self.spot.xy
            let wash = self.spot.z
            let own = f16(self.tint.w)
            let color = self.half3(self.tint.rgb)
            let mid = mix(self.half3(self.fft_mid.rgb), color, own)
            if self.style.x > 1.5 {
                let fill = f16(wash * self.opacity)
                return self.widen(mid * fill, fill)
            }
            let band = self.bins.sample_nearest(vec2(uv.x, 0.5))
            let phase = fract(uv.x * self.levels.z)
            let ref_db = self.levels.x
            let px_per_db = self.levels.y
            let y = uv.y * self.levels.w
            let line_y = (ref_db - mix(band.x, band.y, phase)) * px_per_db
            let lo_y = (ref_db - band.w) * px_per_db
            let hi_y = (ref_db - band.z) * px_per_db
            // Whole fragment quads above and below the measured column need
            // only the background or fill. Two physical pixels cover the widest AA stroke.
            if y < lo_y - 2.5 { return vec4(0.0) }
            if y > hi_y + 2.5 {
                let fill = f16((1.0 - self.style.x) * wash * self.opacity)
                return self.widen(mid * fill, fill)
            }
            let slope = (band.y - band.x) * px_per_db
            let gap = abs(y - line_y) / sqrt(1.0 + slope * slope)
            let extent = max(lo_y - y, y - hi_y)
            let line = 1.0 - smoothstep(0.32 + self.style.x * 0.6, 1.28 + self.style.x * 0.8, max(gap, extent))
            // Subpixel maxima/minima within a column still get a stroke.
            let tip = min((ref_db - band.x) * px_per_db, (ref_db - band.y) * px_per_db)
            let foot = max((ref_db - band.x) * px_per_db, (ref_db - band.y) * px_per_db)
            let whisker = max(min(tip - y, y - lo_y), min(y - foot, hi_y - y))
            let stroke = f16(max(line, smoothstep(-0.55, 0.45, whisker)))
            let fill = f16((1.0 - self.style.x) * wash * smoothstep(-0.5, 1.0, y - line_y))
            let ramp = mix(self.half3(self.fft_high.rgb), self.half3(self.fft_peak.rgb), f16(1.0 - uv.y))
            let live = mix(ramp, color, own)
            let tint = mix(live, vec3h(0.32h, 0.90h, 0.84h), f16(self.style.x))
            let alpha = stroke + (1.0h - stroke) * fill
            let shown = f16(self.opacity)
            return self.widen((tint * stroke + mid * fill * (1.0h - stroke)) * shown, alpha * shown)
        }
    }

    set_type_default() do #(DrawSpectrogram::script_shader(vm)){
        ..mod.draw.DrawQuad
        history: texture_2d(float)
        // The theme's colour for a level of 0..1: `ramp_texels`.
        ramp: texture_2d(float)
        ring: vec4(0.0)
        time_axis: vec4(0.0)
        levels: vec2(0.0)
        scroll: vec4(0.0)
        reveal: varying(float)
        // The frequency bin of 0..1 and the row counted from the newest.
        history_pos: varying(vec2f)
        vertex: fn() {
            self.reveal = clamp(self.scroll.x + max(0.0, self.draw_pass.time - self.scroll.y) * self.scroll.z, 0.0, 1.0)
            self.vertex_pos = self.clip_and_transform_vertex(self.rect_pos, self.rect_size)
            let elapsed = self.time_axis.x + max(0.0, self.draw_pass.time - self.time_axis.y) * self.time_axis.z
            let timeline_shift = mix(1.0 - self.reveal, 1.0 - elapsed, step(1.5, self.ring.w))
            // Both layouts sample the same frequency-by-acquisition texture.
            // Rotate its coordinates here, before rasterization.
            let at = mix(self.pos, vec2(1.0 - self.pos.y, 1.0 - self.pos.x), step(1.5, self.ring.w))
            self.history_pos = vec2(at.x, at.y * self.ring.x + timeline_shift)
        }
        color_at: fn(level: float) -> vec4 { return self.ramp.sample_nearest(vec2(level, 0.5)) }
        measured_level: fn(rank: float, u: float) -> float {
            if rank < -self.time_axis.w || rank >= self.ring.z { return 0.0 }
            // One extra stored row lets the oldest sweep leave the viewport
            // smoothly when the ring is full and a new one arrives.
            let row = fract((self.ring.y - max(rank, 0.0) + 0.5) / (self.ring.x + 1.0) + 1.0)
            return (self.history.sample_nearest(vec2(u, row)).x - self.levels.x) / self.levels.y
        }
        pixel: fn() {
            if self.ring.w > 0.5 && self.ring.w < 1.5 { return self.color_at(self.pos.x) }
            let position = self.history_pos.y
            let edge = floor(position + 0.5)
            let from_edge = position - edge
            // Fractional coverage of a moving pixel boundary. Both colors
            // come from measured rows; the stored dB values remain discrete.
            if abs(from_edge) < self.scroll.w {
                let before = self.color_at(self.measured_level(edge - 1.0, self.history_pos.x))
                let after = self.color_at(self.measured_level(edge, self.history_pos.x))
                return mix(before, after, 0.5 + 0.5 * from_edge / self.scroll.w)
            }
            return self.color_at(self.measured_level(floor(position), self.history_pos.x))
        }
    }

    set_type_default() do #(DrawSpectrumFlyout::script_shader(vm)){
        ..mod.draw.DrawQuad,
        ..SpectrumInk
        records: texture_2d(float)
        axes: vec4(0.0)
        atlas_pixel: vec2(0.0)
        layers: vec4(0.0)
        clock: vec4(0.0)
        domain: varying(vec3f)
        lane: varying(float)
        ink: varying(vec4f)
        projection: fn(edge: float) -> vec2 {
            let phase = clamp(self.clock.x + max(0.0, self.draw_pass.time - self.clock.y) * self.clock.z, 0.0, 1.0)
            let age = max(0.0, mix(self.layers.z, self.layers.w, edge) - (1.0 - phase) * self.clock.w)
            let z = age / (1.25 + age)
            return vec2(1.0 / (1.0 + 2.35 * self.axes.z * z), z)
        }
        knot: fn() -> vec3 {
            // Each knot is one original FFT bin. Wrap wide spectra onto
            // multiple physical atlas rows without filtering across a seam.
            let bin = self.geom.pos.x
            let edge = self.geom.pos.y
            let row = mix(self.layers.x, self.layers.y, edge)
            let packed = bin * self.atlas_pixel.x
            let uv = vec2(fract(packed) + 0.5 * self.atlas_pixel.x, row + floor(packed) * self.atlas_pixel.y)
            let db = self.records.sample_nearest(uv, 0.0).x
            return vec3(bin, edge, db)
        }
        vertex: fn() {
            let knot = self.knot()
            let bin = knot.x
            let edge = knot.y
            let level = clamp((knot.z - self.axes.x) * self.axes.y, 0.0, 1.0)
            let projection = self.projection(edge)
            let scale = projection.x
            let z = projection.y
            let frequency = bin * self.axes.w
            let xy = self.rect_pos + self.rect_size * mix(vec2(0.66, 0.045), vec2(frequency, 1.0 - level), scale)
            let clipped = clamp(clamp(xy, self.draw_clip.xy, self.draw_clip.zw) + self.draw_list.view_shift,
                self.draw_list.view_clip.xy, self.draw_list.view_clip.zw)
            self.world = self.draw_list.view_transform * vec4(clipped.x, clipped.y, self.draw_depth + self.draw_call.zbias, 1.0)
            self.vertex_pos = self.draw_pass.camera_projection * (self.draw_pass.camera_view * self.world)
            self.domain = vec3(frequency, level, z)
            self.lane = edge
            // On the panel, interpolate palette and directional lighting over
            // each filled triangle. The desktop uses its fragment normal below.
            let light = (0.78 + 0.14 * (1.0 - edge)) * (1.0 - 0.20 * z)
            let alpha = 0.98 * step(0.00001, level)
            self.ink = vec4(self.fft_color(level) * light * alpha, alpha)
        }
        pixel: fn() {
            if self.domain.y < 0.00001 { return vec4(0.0) }
            let n = cross(dFdx(self.domain), dFdy(self.domain))
            let normal = n / max(length(n), 0.00000001)
            let light = abs(dot(normal, vec3(-0.35, 0.84, 0.41)))
            let px = max(abs(dFdx(self.lane)) + abs(dFdy(self.lane)), 0.001)
            let crest = 1.0 - smoothstep(0.0, min(1.2 * px, 0.42), self.lane)
            let base = self.fft_color(self.domain.y)
            let shade = (0.62 + 0.22 * light + 0.16 * crest) * (1.0 - 0.25 * self.domain.z)
            let color = base * shade + self.fft_peak.rgb * (0.09 * crest)
            return vec4(color * 0.96, 0.96)
        }
    }

    set_type_default() do #(DrawSpectrumImage::script_shader(vm)){
        ..mod.draw.DrawQuad
        image: texture_2d(float)
        clock: vec4(0.0)
        view: vec4(0.0)
        vertex: fn() {
            let phase = clamp(self.clock.x + max(0.0, self.draw_pass.time - self.clock.y) * self.clock.z, 0.0, 1.0)
            let scale = exp2(-self.view.y * (self.view.x - 1.0 + phase))
            let origin = mix(vec2(0.66, 0.045), vec2(0.0, self.view.z), scale)
            self.vertex_pos = self.clip_and_transform_vertex(self.rect_pos + self.rect_size * origin,
                self.rect_size * vec2(1.0, self.view.w) * scale)
        }
        pixel: fn() { return self.image.sample(self.pos) }
    }

    mod.widgets.DsoPreviewLayer = set_type_default() do #(DsoPreviewLayer::register_widget(vm)){
        draw_image +: {
            image: texture_2d(float)
            pixel: fn() { return self.image.sample(self.pos) * self.color.a }
        }
    }
    let PanelRibbon = {
        knot: fn() -> vec3 {
            let signed_bin = self.geom.pos.x
            return vec3(abs(signed_bin) - 1.0, step(signed_bin, 0.0), self.geom.pos.y)
        }
    }
    mod.widgets.DsoPlot = set_type_default() do #(DsoPlot::register_widget(vm)){
        width: Fill height: Fill
        history_bins: 0
        draw_panel_surface +: {
            facets: vertex_buffer(mod.geom.IcoVertex, mod.geom.IcoGeom)
            mvp: uniform(mat4x4f(
                1.0, 0.0, 0.0, 0.0,
                0.0, 1.0, 0.0, 0.0,
                0.0, 0.0, 1.0, 0.0,
                0.0, 0.0, 0.0, 1.0
            ))
            tint: varying(vec4f)
            vertex: fn() {
                let at = self.facets.pos
                let now = self.clock.x + self.clock.w * max(0.0, self.draw_pass.time - self.clock.y)
                let meta = self.records.sample_nearest(vec2(self.facets.normal.w, 0.5), 0.0)
                let front = self.age_depth(now, meta.x)
                let back = self.age_depth(now, meta.y)
                let z = mix(front, back, at.z)
                let scale = 1.0 / (1.0 + 2.65 * self.format.x * z)
                let point = self.rect_pos + self.rect_size * mix(vec2(0.62, 0.015), at.xy, scale)
                let clipped = clamp(clamp(point, self.draw_clip.xy, self.draw_clip.zw) + self.draw_list.view_shift,
                    self.draw_list.view_clip.xy, self.draw_list.view_clip.zw)
                self.vertex_pos = self.mvp * vec4(clipped.x, clipped.y, self.draw_depth + self.draw_call.zbias, 1.0)
                let n = self.facets.normal.xyz * vec3(back - front, back - front, 1.0)
                let light = abs(dot(n, vec3(-0.40, 0.82, 0.41))) / max(length(n), 0.00000001)
                self.facet = vec4(at.z, at.w, 0.53 + 0.34 * light, 0.045 + 0.07 * meta.z)
                let green = mix(self.ink.rgb, self.tail_ink.rgb, smoothstep(0.0, 0.48, z))
                let alpha = self.ink.a * 0.98
                self.tint = vec4(mix(green, vec3(0.09, 0.38, 0.39), smoothstep(0.29, 0.94, z)) * alpha, alpha)
            }
            fragment: fn() {
                self.fb0 = self.pixel()
            }
            pixel: fn() {
                if self.facet.y < 0.9999 { return vec4(0.0) }
                let width = max(abs(dFdx(self.facet.x)) + abs(dFdy(self.facet.x)), 0.001)
                let ridge = 1.0 - smoothstep(0.0, min(width * 0.9, 0.32), self.facet.x)
                return vec4(self.tint.rgb * (self.facet.z + ridge * self.facet.w), self.tint.a)
            }
        }
        draw_fft_panel +: {
            ..PanelRibbon
            projection: fn(edge: float) -> vec2 {
                let phase = clamp(self.clock.x + max(0.0, self.draw_pass.time - self.clock.y) * self.clock.z, 0.0, 1.0)
                return vec2(exp2(-self.axes.z * phase * edge), 0.0)
            }
            pixel: fn() {return self.ink}
        }
        draw_fft_block +: {
            ..PanelRibbon
            // This retained pass has no display-clock dependency. Both scales
            // are fixed when the block is painted from the full-bin mesh.
            projection: fn(edge: float) -> vec2 {return vec2(mix(self.layers.z, self.layers.w, edge), 0.0)}
            pixel: fn() {return self.ink}
        }
        trace_color: #xffda85
        phosphor_tail_color: #xe383e8
        trigger_color: #xf8b56c
        grid_color: #x3e2d51
        axis_color: #x745987
        surface_color: #x191127
        draw_text +: {color: #xc4acd9 text_style: theme.font_code{font_size: 9}}
        draw_readout +: {color: #xf4e9ff text_style: theme.font_code{font_size: 11}}
        draw_meter_label +: {color: #xeaf1ed text_style: theme.font_bold{font_size: 15}}
    }
    mod.widgets.DsoPreview = mod.widgets.DsoPlot{
        width: Fill height: Fill preview_kind: 1 history_bins: 64
        draw_text.text_style.font_size: 8
    }
}

#[derive(Script, ScriptHook)]
#[repr(C)]
pub struct DrawMeterKey {
    #[deref] draw_super: DrawQuad,
    #[live] glass: Vec4f,
    #[live] accent: Vec4f,
    #[live] state: Vec2f,
}

#[derive(Script, ScriptHook)]
#[repr(C)]
pub struct DrawMeterStroke {
    #[deref] draw_super: DrawQuad,
    #[live] ink: Vec4f,
    #[live] segment: Vec4f,
    #[live] brush: Vec2f,
}

#[derive(Script, ScriptHook)]
#[repr(C)]
pub struct DrawFadingStroke {
    #[deref] draw_super: DrawMeterStroke,
    #[live] excitation: f32,
    #[live] decay: Vec2f,
}

#[derive(Script, ScriptHook)]
#[repr(C)]
pub struct DrawPhaseStroke {
    #[deref] draw_super: DrawMeterStroke,
    #[live] atlas: Vec3f,
}

#[derive(Script, ScriptHook)]
#[repr(C)]
pub struct DrawPhosphor {
    #[deref] draw_super: DrawQuad,
    #[live] ink: Vec4f,
    #[live] tail_ink: Vec4f,
    #[live] grade: Vec4f,
    // Monotonic time at this draw, corresponding pass time, and the STOP-held stamp.
    #[live] clock: Vec4f,
    #[live] decay: Vec2f,
    // Normalized origin and extent of the visible region in the history texture.
    #[live] uv_window: Vec4f,
}

#[derive(Script, ScriptHook)]
#[repr(C)]
pub struct DrawWaterfall {
    #[deref] draw_super: DrawQuad,
    #[live] ink: Vec4f,
    #[live] tail_ink: Vec4f,
    // Plot time, reference pass time, front timestamp, animation rate.
    #[live] clock: Vec4f,
    // Atlas row and acquisition timestamp of each side of this strip.
    #[live] pair: Vec4f,
    // Perspective depth, surface selection and inverse bin count.
    #[live] format: Vec3f,
    // Smooth surface lighting, highlighted acquisition, physical pixel size and ridge width.
    #[live] style: Vec4f,
}

#[derive(Script, ScriptHook)]
#[repr(C)]
pub struct DrawSpectrumTrace {
    #[deref] draw_super: DrawQuad,
    // Top dBV, physical pixels per dB, number of texture columns, physical height.
    #[live] levels: Vec4f,
    // Comparison ink and rotated frequency axis for the spectrogram side profile.
    #[live] style: Vec2f,
    // A channel's own colour in place of the theme's, by its alpha.
    #[live] tint: Vec4f,
    #[live(1.0)] opacity: f32,
}

#[derive(Script, ScriptHook)]
#[repr(C)]
pub struct DrawSpectrogram {
    #[deref] draw_super: DrawQuad,
    // Visible rows, newest slot, occupied rows, layout (0 stacked, 1 key, 2 right-to-left).
    #[live] ring: Vec4f,
    #[live] time_axis: Vec4f,
    #[live] levels: Vec2f,
    // Frozen/start phase, pass-clock anchor, rows per second, half a display pixel in rows.
    #[live] scroll: Vec4f,
}

#[derive(Script, ScriptHook)]
#[repr(C)]
pub struct DrawSpectrumFlyout {
    #[deref] draw_super: DrawQuad,
    // Floor dBV, inverse amplitude range, perspective depth, inverse last bin.
    #[live] axes: Vec4f,
    #[live] atlas_pixel: Vec2f,
    // Texture row of each neighboring FFT; their observed ages in seconds.
    #[live] layers: Vec4f,
    // Bounded display-clock movement between two measured acquisitions.
    #[live] clock: Vec4f,
}

#[derive(Script, ScriptHook)]
#[repr(C)]
pub struct DrawSpectrumImage {
    #[deref] draw_super: DrawQuad,
    #[live] clock: Vec4f,
    // Rank of the block's front sweep, zoom rate, top and height within the plot.
    #[live] view: Vec4f,
}

#[derive(Script, ScriptHook, Widget)]
pub struct DsoPlot {
    #[uid] uid: WidgetUid,
    #[walk] walk: Walk,
    #[redraw] #[live] draw_rect: DrawColor,
    #[live] draw_text: DrawText,
    #[live] draw_readout: DrawText,
    #[live] draw_meter_key: DrawMeterKey,
    #[live] draw_meter_label: DrawText,
    #[live] draw_meter_stroke: DrawMeterStroke,
    #[live] draw_phase_stroke: DrawPhaseStroke,
    #[rust] phase_records: [Option<phase_plot::PhaseRecord>; 4],
    #[rust] math_records: [Option<math_plot::MathRecord>; 4],
    #[live] draw_fading_stroke: DrawFadingStroke,
    #[rust] trace_weight: f64,
    #[rust] applied_theme: Option<crate::display_appearance::Theme>,
    #[rust] appearance: crate::display_appearance::Appearance,
    #[live] draw_phosphor: DrawPhosphor,
    #[rust] phosphor: [Option<PhosphorHistory>; 4],
    #[live] draw_waterfall: DrawWaterfall,
    #[live] draw_panel_surface: DrawWaterfall,
    #[rust] waterfall_history: [Option<WaterfallHistory>; 4],
    #[live] draw_spectrum: DrawSpectrumTrace,
    #[live] draw_spectrogram: DrawSpectrogram,
    #[live] draw_fft_flyout: DrawSpectrumFlyout,
    #[live] draw_fft_panel: DrawSpectrumFlyout,
    #[live] draw_fft_block: DrawSpectrumFlyout,
    #[live] draw_fft_image: DrawSpectrumImage,
    #[rust] spectrum_history: [Option<SpectrumHistory>; 4],
    #[rust] scroll_history: [Option<SpectrumHistory>; 4],
    #[rust] fft_inks: [Option<spectrum_plot::FftInk>; 4],
    #[rust] logic_lanes: [LogicLanes; 4],
    #[live] history_bins: u32,
    #[live] preview_kind: u32,
    #[live] raw_inspection: bool,
    #[live] meter_history_only: bool,
    /// The parent has painted the theme's surface colour under the whole plot.
    #[live] on_surface: bool,
    #[rust] raw_segments: Vec<wave_stroke::Segment>,
    #[rust] preview: Preview,
    #[rust] detached_preview: bool,
    #[rust] preview_slot: Option<(Rect, Rect)>,
    #[live] trace_color: Vec4f,
    #[rust] trace_overrides: [Option<Vec4f>; 4],
    #[live] phosphor_tail_color: Vec4f,
    #[live] trigger_color: Vec4f,
    #[live] grid_color: Vec4f,
    #[live] axis_color: Vec4f,
    #[live] surface_color: Vec4f,
    #[rust] area: Area,
    #[rust] panes: [Option<(Rect, u8, usize)>; 4],
    #[rust] channel_targets: [Option<ChannelTarget>; 4],
    /// The USB packets of the strips, by where a tap finds them.
    #[rust] usb_targets: Vec<(Rect, u32)>,
    #[rust] swipe: Option<PaneSwipe>,
    #[rust] peer_swipe: Option<crate::screen_sync::Slide>,
    #[rust] cursor_drag: Option<CursorDrag>,
    /// The parts that only the desktop bench shows; none in the touch layout.
    #[rust] bench: Option<BenchView>,
    #[rust] bench_drag: Option<BenchDrag>,
    #[rust] navigation: axis_navigation::Navigation,
    #[rust] wave_zoom: bool,
    #[rust] history_record: Option<u64>,
    #[rust] live_records: [Option<TraceRecord>; 4],
}

#[cfg(test)]
pub(crate) fn test_waveform(id: u64) -> Frame {
    let mut f = Frame { timing_cache: Default::default(), unit: Default::default(), synthetic_warmup: false, phase_raw: None, timed_samples: None, sequence: 9, channel: Channel::Ch2, channel_enabled: [true; 4],
        samples: vec![0.; 401], dc_volts: 0., mean_volts: 0., rms_volts: 0., min_volts: -2., max_volts: 2.,
        clipped: false, x_increment: 0.0001, adc_sample_rate_hz: 10_000., x_origin: -0.020,
        volts_per_div: 1.0, offset_volts: 0.25, seconds_per_div: 0.004, delay_seconds: 0.003,
        coupling: Coupling::DC, trigger_status: TriggerStatus::Stopped, trigger: None, running: false,
        trigger_level: 0., source_elapsed_ns: None, trigger_clock: None, received_at: Instant::now(), transfer_fps: 0., hardware_frames: id, hardware_fps: 0. };
    f.samples[110] = -2.0; // -9 ms: in the full capture but outside the zoom.
    f.samples[260] = 2.0;  // +6 ms: in both windows.
    f
}

fn rectangle(x: f64, y: f64, w: f64, h: f64) -> Rect {
    Rect {pos: dvec2(x, y), size: dvec2(w, h)}
}

fn sample_at(samples: &[f32], position: f64) -> f64 {
    let index = position.floor() as usize;
    let a = samples[index] as f64;
    let b = samples[(index + 1).min(samples.len() - 1)] as f64;
    a + (b - a) * position.fract()
}

fn displayed_time_div(frame: &Frame, zoom: bool) -> f64 {
    if zoom { frame.seconds_per_div * 0.25 } else { frame.seconds_per_div }
}

#[derive(PartialEq)]
struct PlotCalibration {
    columns: usize,
    rows: usize,
    width: f64,
    height: f64,
    pixel: f64,
    channel: Channel,
    coupling: Coupling,
    volts_per_div: f64,
    offset_volts: f64,
    seconds_per_div: f64,
    delay_seconds: f64,
    x_origin: f64,
    x_increment: f64,
}

impl PlotCalibration {
    fn new(plot: Rect, pixel: f64, frame: &Frame, zoom: bool) -> Self {
        Self {
            columns: (plot.size.x / pixel).ceil() as usize,
            rows: (plot.size.y / pixel).ceil() as usize,
            width: plot.size.x, height: plot.size.y, pixel,
            channel: frame.channel, coupling: frame.coupling, volts_per_div: frame.volts_per_div,
            offset_volts: frame.offset_volts, seconds_per_div: displayed_time_div(frame, zoom),
            delay_seconds: frame.delay_seconds, x_origin: frame.x_origin, x_increment: frame.x_increment,
        }
    }
}

const DEVICE_HISTORY_ROWS: usize = 32;
const DESKTOP_HISTORY_ROWS: usize = 64;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(usize)]
enum HistoryDetail {
    Bins64 = 64,
    Bins128 = 128,
    Bins256 = 256,
    Bins512 = 512,
    Bins1024 = 1024,
}

impl HistoryDetail {
    fn select(physical_width: usize, requested: u32, desktop: bool, active_channels: usize) -> Self {
        match requested {
            64 => Self::Bins64,
            128 => Self::Bins128,
            256 => Self::Bins256,
            512 if desktop => Self::Bins512,
            1024 if desktop => Self::Bins1024,
            _ if desktop && physical_width >= 1800 => Self::Bins1024,
            _ if desktop && physical_width >= 1050 => Self::Bins512,
            _ if desktop => Self::Bins256,
            _ if physical_width < 240 => Self::Bins64,
            _ if physical_width >= 700 && active_channels <= 2 => Self::Bins256,
            _ => Self::Bins128,
        }
    }
}

// The primary trace keeps one interval per physical screen pixel. Historical
// rows retain both extrema in every bin, along with their actual sample times.
fn reduce_history(frame: &Frame, seconds_per_div: f64, output: &mut [f32]) {
    output.fill(-1.0);
    let stored_bins = output.len() / 4;
    if frame.samples.is_empty() || !(frame.x_increment > 0.0 && seconds_per_div > 0.0 && frame.volts_per_div > 0.0) { return; }
    let span = 10.0 * seconds_per_div;
    let start = (frame.delay_seconds - span * 0.5 - frame.x_origin) / frame.x_increment;
    let length = span / frame.x_increment;
    let last = (frame.samples.len() - 1) as f64;
    let px = |i: f64| ((i - start) / length).clamp(0.0, 1.0) as f32;
    let py = |v: f64| (0.5 - (v + frame.offset_volts) / (8.0 * frame.volts_per_div)) as f32;
    for (bin, texel) in output.chunks_exact_mut(4).enumerate() {
        let left = start + bin as f64 * length / stored_bins as f64;
        let right = start + (bin + 1) as f64 * length / stored_bins as f64;
        if right < 0.0 || left > last { continue; }
        let a = left.max(0.0);
        let b = right.min(last);
        let mut low = (a, sample_at(&frame.samples, a));
        let mut high = low;
        let end = (b, sample_at(&frame.samples, b));
        for index in a.ceil() as usize..=b.floor() as usize {
            let value = frame.samples[index] as f64;
            if value < low.1 { low = (index as f64, value); }
            if value > high.1 { high = (index as f64, value); }
        }
        if end.1 < low.1 { low = end; }
        // Include both endpoints of a constant interval.
        if end.1 >= high.1 { high = end; }
        if py(high.1) > 1.0 || py(low.1) < 0.0 { continue; }
        let (a, b) = if low.0 <= high.0 { (low, high) } else { (high, low) };
        texel.copy_from_slice(&[px(a.0), py(a.1).clamp(0.0, 1.0), px(b.0), py(b.1).clamp(0.0, 1.0)]);
    }
}

// Preserve both extrema and their chronological order when packing the measured
// rows into a coarser atlas. Full-detail rows remain available when a live
// detail change requests a finer mesh, including while the instrument is held.
fn pack_history_row(source: &[f32], destination: &mut [f32]) {
    if source.len() == destination.len() {
        destination.copy_from_slice(source);
        return;
    }
    let group = source.len() / (destination.len() / 4);
    for (bins, out) in source.chunks_exact(group).zip(destination.chunks_exact_mut(4)) {
        let mut top = (0.0, f32::INFINITY);
        let mut bottom = (0.0, f32::NEG_INFINITY);
        for p in bins.chunks_exact(2) {
            if p[0] < 0.0 { continue; }
            if p[1] < top.1 { top = (p[0], p[1]); }
            if p[1] >= bottom.1 { bottom = (p[0], p[1]); }
        }
        if top.1 > bottom.1 {
            out.fill(-1.0);
        } else {
            let (a, b) = if top.0 <= bottom.0 { (top, bottom) } else { (bottom, top) };
            out.copy_from_slice(&[a.0, a.1, b.0, b.1]);
        }
    }
}

fn history_atlas(cx: &mut Cx, detail: HistoryDetail, rows: &[f32], capacity: usize) -> Texture {
    let stored_stride = rows.len() / capacity;
    let bins = detail as usize;
    let mut data = vec![0.0; bins * capacity * 4];
    for (source, dest) in rows.chunks_exact(stored_stride).zip(data.chunks_exact_mut(bins * 4)) {
        pack_history_row(source, dest);
    }
    Texture::new_with_format(cx, TextureFormat::VecRGBAf32 {
        width: bins, height: capacity, data: Some(data), updated: TextureUpdated::Full,
    })
}

// Surface stitches neighboring acquisitions together. Waterfall draws one
// antialiased segment between each pair of time-ordered extrema within a row.
fn history_geometry(cx: &mut Cx, surface: bool, detail: HistoryDetail) -> GeometryId {
    let keys = if surface {
        [id!(dso_surface_64), id!(dso_surface_128), id!(dso_surface_256), id!(dso_surface_512), id!(dso_surface_1024)]
    } else {
        [id!(dso_stroke_64), id!(dso_stroke_128), id!(dso_stroke_256), id!(dso_stroke_512), id!(dso_stroke_1024)]
    };
    let bins = detail as usize;
    let key = keys[(bins / 64).ilog2() as usize];
    cx.shared_geometry(key, |cx| {
        let elements = if surface { bins } else { 2 * bins - 1 };
        let mut vertices = Vec::with_capacity(elements * 8);
        let mut indices = Vec::with_capacity(elements * 12);
        for bin in 0..elements {
            for x in [bin as f32 + 0.125, bin as f32 + 0.875] {
                vertices.extend_from_slice(&[x, 0.0, x, 1.0]);
            }
        }
        for knot in 0..2 * elements - 1 {
            if !surface && knot % 2 != 0 { continue; }
            let i = 2 * knot as u32;
            indices.extend_from_slice(&[i, i + 1, i + 2, i + 2, i + 1, i + 3]);
        }
        let geometry = Geometry::new(cx);
        geometry.update(cx, indices, vertices);
        geometry
    })
}

struct WaterfallHistory {
    panel: Option<PanelSurface>,
    calibration: PlotCalibration,
    detail: HistoryDetail,
    stored_rows: Vec<f32>,
    atlas: Texture,
    origin: Instant,
    stopped_at: Option<Instant>,
    record: Option<WaveformRecord>,
    stamps: Vec<f32>,
    next: usize,
    len: usize,
}

impl WaterfallHistory {
    fn new(cx: &mut Cx, calibration: PlotCalibration, detail: HistoryDetail, desktop: bool, preview: bool, origin: Instant) -> Self {
        let (capacity, stored_bins) = if preview { (preview_plot::HISTORY_ROWS, 64) }
            else if desktop { (DESKTOP_HISTORY_ROWS, 1024) } else { (DEVICE_HISTORY_ROWS, 256) };
        let stored_rows = vec![-1.0; stored_bins * capacity * 4];
        let atlas = history_atlas(cx, detail, &stored_rows, capacity);
        Self { panel: None, calibration, detail, stored_rows, atlas, origin, stopped_at: None, record: None,
            stamps: vec![0.0; capacity], next: 0, len: 0 }
    }

    fn set_detail(&mut self, cx: &mut Cx, detail: HistoryDetail) {
        if detail != self.detail {
            self.atlas = history_atlas(cx, detail, &self.stored_rows, self.stamps.len());
            self.detail = detail;
            self.panel = None;
        }
    }

    fn slot(&self, age_order: usize) -> usize {
        (self.next + self.stamps.len() - 1 - age_order) % self.stamps.len()
    }

    fn observe(&mut self, cx: &mut Cx, frame: &Frame) {
        let fresh = self.record != Some(frame.waveform_record());
        if frame.running { self.stopped_at = None; }
        else if fresh || self.stopped_at.is_none() { self.stopped_at = Some(Instant::now()); }
        if !fresh { return; }
        self.record = Some(frame.waveform_record());
        let stamp = frame.received_at.saturating_duration_since(self.origin).as_secs_f32();
        // A surface strip needs two edges, even on the first display frame.
        if self.len == 0 && frame.synthetic_warmup {
            self.push(cx, frame, stamp - crate::capture::WARMUP_INTERVAL.as_secs_f32());
        }
        self.push(cx, frame, stamp);
    }

    fn push(&mut self, cx: &mut Cx, frame: &Frame, stamp: f32) {
        let slot = self.next;
        if let Some(panel) = &mut self.panel { panel.invalidate(slot); }
        self.next = (self.next + 1) % self.stamps.len();
        self.len = (self.len + 1).min(self.stamps.len());
        self.stamps[slot] = stamp;
        let stored_stride = self.stored_rows.len() / self.stamps.len();
        let row = &mut self.stored_rows[slot * stored_stride..(slot + 1) * stored_stride];
        reduce_history(frame, self.calibration.seconds_per_div, row);
        let bins = self.detail as usize;
        let stride = bins * 4;
        let mut data = self.atlas.take_vec_f32(cx);
        pack_history_row(row, &mut data[slot * stride..(slot + 1) * stride]);
        self.atlas.put_back_vec_f32(cx, data, Some(RectUsize::new(
            PointUsize::new(0, slot), SizeUsize::new(bins, 1))));
    }
}

pub(super) fn compose_mvp(projection: &Mat4f, view: &Mat4f, model: &Mat4f) -> Mat4f {
    let mv = Mat4f::mul(view, model);
    Mat4f::mul(projection, &mv)
}

impl DsoPlot {
    fn panel_surface_mvp(cx: &Cx2d, fallback: Rect) -> Mat4f {
        let pass_id = cx.current_pass_id();
        let pass = &cx.passes[pass_id];
        let (projection, view) = if pass.keep_camera_matrix {
            (pass.pass_uniforms.camera_projection, pass.pass_uniforms.camera_view)
        } else {
            let dpi = cx.current_dpi_factor();
            let mut pass_rect = cx.get_pass_rect(pass_id, dpi).unwrap_or(fallback);
            if let CxDrawPassParent::Window(w) = pass.parent {
                if cx.windows.is_valid(w) && cx.windows[w].window_geom.inner_size.x > 0.0 {
                    pass_rect.size = cx.windows[w].window_geom.inner_size;
                }
            }
            let offset = pass_rect.pos + pass.view_shift;
            let size = pass_rect.size * pass.view_scale;
            let proj = Mat4f::ortho(
                offset.x as f32,
                (offset.x + size.x) as f32,
                offset.y as f32,
                (offset.y + size.y) as f32,
                100.0,
                -100.0,
                1.0,
                1.0,
            );
            let view = match &pass.sploded {
                Some(params) => params.camera_view(offset, size),
                None => Mat4f::identity(),
            };
            (proj, view)
        };
        let model = cx.draw_list_stack.last()
            .map(|&list_id| cx.draw_lists[list_id].draw_list_uniforms.view_transform)
            .unwrap_or_else(Mat4f::identity);
        compose_mvp(&projection, &view, &model)
    }

    fn draw_history(&mut self, cx: &mut Cx2d, plot: Rect, frame: &Frame, pixel: f64, depth: f64, surface: bool, overlay: bool) {
        let i = usize::from(frame.channel.number() - 1);
        let (ink, tail) = self.waveform_colors(frame.channel);
        let calibration = PlotCalibration::new(plot, pixel, frame, self.wave_zoom);
        let preview = self.preview_kind != 0;
        let desktop = cfg!(target_os = "macos") || (pixel < 0.8 && calibration.columns >= 1200);
        let ridge_weight = (self.line_weight() * 0.65).max(0.75 * pixel);
        let active_channels = frame.channel_enabled.iter().filter(|&&on| on).count().max(1);
        let detail = if preview { HistoryDetail::Bins64 } else { HistoryDetail::select(calibration.columns, self.history_bins, desktop, active_channels) };
        if self.waterfall_history[i].as_ref().is_none_or(|h| h.calibration != calibration
            || h.record.is_some_and(|id| frame.waveform_record() < id))
        {
            self.waterfall_history[i] = Some(WaterfallHistory::new(cx, calibration, detail, desktop, preview, frame.received_at));
        }
        let history = self.waterfall_history[i].as_mut().unwrap();
        history.set_detail(cx, detail);
        history.observe(cx, frame);
        if history.len > 1 {
            self.draw_rect.end_many_instances(cx);
            let panel = !desktop && surface;
            if panel && history.panel.is_none() {
                history.panel = Some(PanelSurface::new(cx, history.stamps.len(), detail as usize));
            }
            let pass_time = cx.passes[cx.current_pass_id()].pass_uniforms.time;
            let now = self.history_record.map(|_| frame.received_at).or(history.stopped_at).unwrap_or_else(Instant::now)
                .saturating_duration_since(history.origin).as_secs_f32();
            let front_stamp = history.stamps[history.slot(0)];
            let clock = vec4f(now, pass_time, front_stamp, if frame.running && self.history_record.is_none() { 1.0 } else { 0.0 });
            let format = vec3f(depth.clamp(0.2, 1.0) as f32, if surface { 1.0 } else { 0.0 }, 1.0 / detail as usize as f32);
            if panel {
                let mvp = Self::panel_surface_mvp(cx, plot);
                let (geometry_id, meta_texture) = history.panel.as_mut().unwrap()
                    .batch(cx, &history.stored_rows, &history.stamps, history.next, history.len);
                let draw = &mut self.draw_panel_surface;
                draw.ink = ink;
                if overlay && surface { draw.ink.w *= 0.62; }
                draw.tail_ink = tail;
                draw.clock = clock;
                draw.format = format;
                draw.style = vec4f(0.0, 0.0, pixel as f32, ridge_weight as f32);
                draw.pair = Vec4f::default();
                draw.draw_vars.geometry_id = Some(geometry_id);
                draw.draw_vars.set_texture(0, meta_texture);
                draw.draw_vars.set_uniform(cx, id!(mvp), &mvp.v);
                draw.draw_abs(cx, plot);
            } else {
                let draw = &mut self.draw_waterfall;
                draw.draw_vars.geometry_id = Some(history_geometry(cx, surface, detail));
                draw.draw_vars.set_texture(0, &history.atlas);
                draw.ink = ink;
                if overlay && surface { draw.ink.w *= 0.62; }
                draw.tail_ink = tail;
                draw.clock = clock;
                draw.format = format;
                draw.begin_many_instances(cx);
                // The static index buffer is instanced from the farthest pair
                // forward for deterministic visibility without a UI depth buffer.
                for rank in (1..history.len).rev() {
                    let far = history.slot(rank);
                    let near = if surface { history.slot(rank - 1) } else { far };
                    let v = |slot: usize| (slot as f32 + 0.5) / history.stamps.len() as f32;
                    draw.style = vec4f(if desktop { 1.0 } else { 0.0 }, if near % 4 == 0 { 1.0 } else { 0.0 }, pixel as f32, ridge_weight as f32);
                    draw.pair = vec4f(v(near), v(far), history.stamps[near], history.stamps[far]);
                    draw.draw_abs(cx, plot);
                }
                draw.end_many_instances(cx);
            }
            self.draw_rect.begin_many_instances(cx);
        }
        // Calibrated full-resolution front edge exactly matches the labeled 2D
        // axes; only the older records receive a perspective transformation.
        if !overlay { self.live_trace(cx, plot, frame, pixel, ink); }
    }


}

fn uses_live_trace(mode: RenderMode, overlay: bool) -> bool {
    mode == RenderMode::Trace
        || overlay && matches!(mode, RenderMode::Waterfall | RenderMode::Surface)
}

fn readout_dc_or_status(frame: &Frame, status: &str) -> String {
    if frame.synthetic_warmup && !status.is_empty() {
        return status.split_whitespace().collect::<Vec<_>>().join(" ");
    }
    match frame.coupling {
        Coupling::AC => "AC coupled".to_owned(),
        Coupling::Ground => "GND".to_owned(),
        _ if frame.clipped => "DC clipped".to_owned(),
        _ if !frame.dc_volts.is_finite() => "DC —".to_owned(),
        _ => format!("DC {}", amount(frame.dc_volts, 4, frame.unit)),
    }
}

fn plot_status_for_frames(frames: &[Option<Arc<Frame>>; 4], history_record: Option<u64>, state_status: &str) -> String {
    if frames.iter().all(Option::is_none) {
        if history_record.is_some() {
            "Shared record unavailable on this display".into()
        } else {
            state_status.to_owned()
        }
    } else if history_record.is_none() && frames.iter().flatten().any(|f| f.synthetic_warmup) {
        crate::capture::WARMUP_STATUS.to_owned()
    } else {
        String::new()
    }
}

impl DsoPlot {
    pub(crate) fn text_width(draw: &DrawText, cx: &mut Cx2d, text: &str) -> f64 {
        // Sizing uses the same shaped advance as draw_abs. Preparing an atlas
        // glyph and a new vector for every character only to read this width
        // would duplicate part of the draw for every numeric and key label.
        let layout = draw.layout(cx, 0.0, 0.0, None, false, Align::default(), text);
        layout.rows.first().filter(|row| !row.glyphs.is_empty())
            .map(|row| f64::from(row.width_in_lpxs * draw.font_scale))
            .unwrap_or_else(|| text.chars().count() as f64 * f64::from(draw.text_style.font_size) * 0.75)
    }

    fn annotation(&mut self, cx: &mut Cx2d, pos: Vec2d, text: &str, width: f64, headline: bool) {
        // Back only the lettering so grid and data still reach every screen edge.
        let mut background = self.surface_color;
        background.w = if headline { 0.88 } else { 0.74 };
        self.draw_rect.color = background;
        let h = if headline { 20.0 } else { 16.0 };
        self.draw_rect.draw_abs(cx, rectangle(pos.x - 3.0, pos.y - 1.0, width + 6.0, h));
        let draw = if headline { &mut self.draw_readout } else { &mut self.draw_text };
        draw.draw_abs(cx, pos, text);
    }

    fn empty_notice(&mut self, cx: &mut Cx2d, plot: Rect, at_origin: bool, reason: &str) {
        let inset = if at_origin && cfg!(target_os = "macos") && plot.size.x > 210.0 { 90.0 } else { 10.0 };
        let y = if at_origin && cfg!(target_os = "macos") && inset < 90.0 { 34.0 } else { 9.0 };
        let max = ((plot.size.x - inset - 8.0) / 7.0).max(3.0) as usize;
        let line = reason.split_whitespace().collect::<Vec<_>>().join(" ");
        let text = if line.chars().count() > max { format!("{}…", line.chars().take(max - 1).collect::<String>()) } else { line };
        self.draw_text.draw_abs(cx, plot.pos + dvec2(inset, y), &text);
    }

    /// Where the readouts of a pane start, and the width they have.
    fn readout_line(plot: Rect, at_window_origin: bool) -> (Vec2d, f64) {
        let native_inset = if at_window_origin && cfg!(target_os = "macos") { 90.0 } else { 10.0 };
        let available = plot.size.x - native_inset - 80.0;
        if available < 270.0 { (dvec2(plot.pos.x + 10.0, plot.pos.y + 44.0), plot.size.x - 20.0) }
        else { (dvec2(plot.pos.x + native_inset, plot.pos.y + 9.0), available) }
    }

    fn annotations(&mut self, cx: &mut Cx2d, plot: Rect, mode: RenderMode, frame: Option<&Frame>, no_data: &str, channel_label: &str, at_window_origin: bool, bottom: f64) {
        let mode_name = Preset::Wave(mode).label();
        let (start, available) = Self::readout_line(plot, at_window_origin);
        let Some(f) = frame else {
            let status = no_data.split_whitespace().collect::<Vec<_>>().join(" ");
            let line = if status.is_empty() { format!("{mode_name}   Awaiting waveform") } else { format!("{mode_name}   {status}") };
            let mut shown = line;
            let max_chars = (available / 8.0).max(10.0) as usize;
            if shown.chars().count() > max_chars {
                shown = shown.chars().take(max_chars.saturating_sub(1)).collect();
                shown.push('…');
            }
            let width = Self::text_width(&self.draw_readout, cx, &shown);
            self.annotation(cx, start, &shown, width, true);
            return;
        };

        let dc = readout_dc_or_status(f, no_data);
        let run = match f.trigger_status {
            TriggerStatus::Stopped => "STOP",
            TriggerStatus::Waiting => "WAIT",
            _ => "RUN",
        };
        let time_div = displayed_time_div(f, self.wave_zoom);
        let labels = [channel_label.to_owned(),
            format!("{}/div", amount(f.volts_per_div, 2, f.unit)), format!("{}/div{}", seconds(time_div, 2), if self.wave_zoom { " (4×)" } else { "" }),
            mode_name.to_owned(), dc, run.to_owned()];
        let normal = self.draw_readout.color;
        let mut drew_status = false;
        let mut x = start.x;
        for (idx, text) in labels.iter().enumerate() {
            let width = Self::text_width(&self.draw_readout, cx, text);
            if x + width > start.x + available { break; }
            self.draw_readout.color = if idx == 0 { self.channel_colors(f.channel).0 } else { normal };
            self.annotation(cx, dvec2(x, start.y), text, width, true);
            if idx == 4 { drew_status = true; }
            x += width + 15.0;
        }
        self.draw_readout.color = normal;
        let fallback_y = if !drew_status && f.synthetic_warmup && !no_data.is_empty() && plot.size.y >= 42.0 {
            let max_w = (plot.size.x - 20.0).max(24.0);
            let mut status = no_data.split_whitespace().collect::<Vec<_>>().join(" ");
            let max_chars = (max_w / 8.0).max(6.0) as usize;
            if status.chars().count() > max_chars {
                status = status.chars().take(max_chars.saturating_sub(1)).collect();
                status.push('…');
            }
            let width = Self::text_width(&self.draw_readout, cx, &status).min(max_w);
            let y = (start.y + 22.0).min(plot.pos.y + plot.size.y - 20.0);
            self.annotation(cx, dvec2(plot.pos.x + 10.0, y), &status, width, true);
            Some(y)
        } else {
            None
        };

        if !self.appearance.show_scale { return; }
        let voltage_ticks: &[i32] = if plot.size.y >= 430.0 { &[-3, -2, -1, 0, 1, 2, 3] } else { &[-2, 0, 2] };
        for &div in voltage_ticks {
            let v = f.volts_per_div * f64::from(-div) - f.offset_volts;
            let text = amount(v, 3, f.unit);
            let width = Self::text_width(&self.draw_text, cx, &text);
            let y = plot.pos.y + plot.size.y * (0.5 + f64::from(div) / 8.0) - 15.0;
            let clear_fallback = fallback_y.is_none_or(|fy| y + 16.0 <= fy || y >= fy + 21.0);
            if clear_fallback && y + 15.0 <= bottom && (y > start.y + 21.0 || start.x - plot.pos.x > width + 12.0) {
                self.annotation(cx, dvec2(plot.pos.x + 7.0, y.max(plot.pos.y + 2.0)), &text, width, false);
            }
        }
        let time_ticks: &[i32] = if plot.size.x >= 780.0 { &[-5, -2, 0, 2, 5] } else { &[-5, 0, 5] };
        for &div in time_ticks {
            let text = seconds(f.delay_seconds + f64::from(div) * time_div, 3);
            let width = Self::text_width(&self.draw_text, cx, &text);
            let axis = plot.size.x * (0.5 + f64::from(div) / 10.0);
            let x = (axis - width * 0.5).clamp(7.0, (plot.size.x - width - 7.0).max(7.0));
            self.annotation(cx, dvec2(plot.pos.x + x, plot.pos.y + plot.size.y - 18.0), &text, width, false);
        }
    }
}

#[derive(Clone, Copy)]
enum ChannelTarget { Label(Rect), Band(Rect) }

impl ChannelTarget {
    fn hit(self, point: Vec2d, overlays_visible: bool) -> bool {
        match self {
            Self::Label(rect) => overlays_visible && rect.contains(point),
            Self::Band(rect) => rect.contains(point),
        }
    }
}

// Order groups by their first configured input, including temporarily disabled
// inputs. A missing readback or a different renderer cannot move a pane.
fn pane_groups(enabled: [bool; 4], view_groups: [u8; 4]) -> ([u8; 4], usize) {
    let mut groups = [0; 4];
    let mut count = 0;
    for (first, id) in view_groups.iter().enumerate() {
        if view_groups[..first].contains(id) { continue; }
        let mut members = 0;
        for i in first..4 {
            if enabled[i] && view_groups[i] == *id { members |= 1 << i; }
        }
        if members != 0 {
            groups[count] = members;
            count += 1;
        }
    }
    (groups, count)
}

fn pane_rect(rect: Rect, layout: ChannelLayout, i: usize, count: usize, pixel: f64) -> Rect {
    if count <= 1 { return rect; }
    let (cols, rows) = match layout {
        ChannelLayout::Rows => (1, count), ChannelLayout::Columns => (count, 1),
        _ if count == 2 && rect.size.x < rect.size.y => (1, 2),
        _ => (2, count.div_ceil(2)),
    };
    let edge = |size: f64, at: usize, parts: usize| {
        if at == parts { size } else { (size * at as f64 / (parts as f64 * pixel)).round() * pixel }
    };
    if layout == ChannelLayout::Overlay && count == 3 {
        let half_w = edge(rect.size.x, 1, 2);
        let half_h = edge(rect.size.y, 1, 2);
        return match i {
            0 => rectangle(rect.pos.x, rect.pos.y, rect.size.x, half_h),
            1 => rectangle(rect.pos.x, rect.pos.y + half_h, half_w, rect.size.y - half_h),
            _ => rectangle(rect.pos.x + half_w, rect.pos.y + half_h, rect.size.x - half_w, rect.size.y - half_h),
        };
    }
    let (col, row) = (i % cols, i / cols);
    let (x, y) = (edge(rect.size.x, col, cols), edge(rect.size.y, row, rows));
    let right = if layout == ChannelLayout::Grid && count == 3 && i == 2 {
        rect.size.x
    } else {
        edge(rect.size.x, col + 1, cols)
    };
    rectangle(rect.pos.x + x, rect.pos.y + y, right - x, edge(rect.size.y, row + 1, rows) - y)
}

/// Enough levels that neighbours differ by at most one step of a colour channel.
const RAMP_TEXELS: usize = 2048;

/// `SpectrumInk.fft_color` for every level of the spectrogram, as opaque BGRA texels.
fn ramp_texels(stops: [Vec4f; 5]) -> Vec<u32> {
    let smooth = |lo: f32, hi: f32, t: f32| { let s = ((t - lo) / (hi - lo)).clamp(0., 1.); s * s * (3. - 2. * s) };
    (0..RAMP_TEXELS).map(|i| {
        let t = i as f32 / (RAMP_TEXELS - 1) as f32;
        let mut color = [stops[0].x, stops[0].y, stops[0].z];
        for (stop, (lo, hi)) in stops[1..].iter().zip([(0., 0.37), (0.30, 0.66), (0.60, 0.87), (0.83, 1.)]) {
            let k = smooth(lo, hi, t);
            for (c, to) in color.iter_mut().zip([stop.x, stop.y, stop.z]) { *c += (to - *c) * k; }
        }
        color.iter().fold(0xff, |texel, c| texel << 8 | (c * 255. + 0.5) as u32)
    }).collect()
}

impl DsoPlot {
    fn apply_plot_theme(&mut self, cx: &mut Cx, theme: crate::display_appearance::Theme) {
        if self.applied_theme == Some(theme) { return; }
        self.applied_theme = Some(theme);
        let stops = theme.spectrum_ramp();
        let uniforms = [id!(fft_floor), id!(fft_low), id!(fft_mid), id!(fft_high), id!(fft_peak)];
        for vars in [&mut self.draw_spectrum.draw_vars,
                     &mut self.draw_fft_flyout.draw_vars, &mut self.draw_fft_panel.draw_vars,
                     &mut self.draw_fft_block.draw_vars] {
            for (id, color) in uniforms.into_iter().zip(stops) {
                vars.set_uniform(cx, id, &[color.x, color.y, color.z, color.w]);
            }
        }
        let format = TextureFormat::VecBGRAu8_32 { width: RAMP_TEXELS, height: 1, data: Some(ramp_texels(stops)), updated: TextureUpdated::Full };
        self.draw_spectrogram.draw_vars.set_texture(1, &Texture::new_with_format(cx, format));
        let p=theme.palette();
        self.surface_color=p.surface; self.grid_color=p.grid; self.axis_color=p.axis;
        self.trace_color=p.ch1; self.phosphor_tail_color=p.tail;
        self.draw_text.color=p.text; self.draw_readout.color=p.readout;
    }

    fn channel_colors(&self, channel: Channel) -> (Vec4f, Vec4f) {
        let paper = self.applied_theme == Some(crate::display_appearance::Theme::Paper);
        let ink = self.trace_overrides[usize::from(channel.number() - 1)].unwrap_or(match channel {
            Channel::Ch1 => self.trace_color,
            Channel::Ch2 if paper => Vec4f::from_u32(0x006978ff),
            Channel::Ch3 if paper => Vec4f::from_u32(0x9c365fff),
            Channel::Ch4 if paper => Vec4f::from_u32(0x3858a1ff),
            Channel::Ch2 => vec4f(0.38, 0.87, 0.99, 1.0),
            Channel::Ch3 => vec4f(1.0, 0.48, 0.71, 1.0),
            Channel::Ch4 => vec4f(0.47, 0.62, 1.0, 1.0),
        });
        if channel == Channel::Ch1 { return (ink, self.phosphor_tail_color); }
        (ink, vec4f(ink.x * 0.55, ink.y * 0.64, ink.z * 0.76, ink.w))
    }

    fn waveform_colors(&self, channel:Channel)->(Vec4f,Vec4f) {
        let (ink,tail)=self.channel_colors(channel);
        (self.appearance.trace_color(ink,self.surface_color),self.appearance.trace_color(tail,self.surface_color))
    }

    /// The plain ground of a pane; nothing to do where the panel already shows that colour.
    fn paint_surface(&mut self, cx: &mut Cx2d, rect: Rect) {
        if self.on_surface { return; }
        self.draw_rect.color = self.surface_color;
        self.draw_rect.draw_abs(cx, rect);
    }

    fn grid(&mut self, cx: &mut Cx2d, plot: Rect, pixel: f64) {
        self.paint_surface(cx, plot);
        self.draw_rect.begin_many_instances(cx);
        let a=self.appearance;
        if a.grid_brightness==0 || a.grid==crate::display_appearance::Grid::None {return;}
        let axis=a.grid_color(self.axis_color,self.surface_color);
        let line=a.grid_color(self.grid_color,self.surface_color);
        for i in 0..=10 {
            if !a.grid.axis(i,10) {continue;}
            self.draw_rect.color = if i == 5 { axis } else if self.applied_theme == Some(crate::display_appearance::Theme::Unicorn) {
                a.grid_color(crate::display_appearance::Theme::prism_grid(i),self.surface_color)
            } else { line };
            let x = (plot.size.x * i as f64 / 10. / pixel).round() * pixel;
            self.draw_rect.draw_abs(cx, rectangle(plot.pos.x + x.min(plot.size.x - pixel), plot.pos.y, pixel, plot.size.y));
        }
        for i in 0..=8 {
            if !a.grid.axis(i,8) {continue;}
            self.draw_rect.color = if i == 4 { axis } else { line };
            let y = (plot.size.y * i as f64 / 8. / pixel).round() * pixel;
            self.draw_rect.draw_abs(cx, rectangle(plot.pos.x, plot.pos.y + y.min(plot.size.y - pixel), plot.size.x, pixel));
        }
        self.draw_rect.color = axis;
        for i in 1..50 {
            let x = plot.pos.x + plot.size.x * i as f64 / 50.;
            self.draw_rect.draw_abs(cx, rectangle(x, plot.pos.y + plot.size.y * 0.5 - 2., pixel, 4.));
        }
    }

    fn markers(&mut self, cx: &mut Cx2d, plot: Rect, pixel: f64, f: &Frame, trigger: Option<crate::TriggerSettings>) {
        self.draw_rect.color = self.channel_colors(f.channel).0;
        let zero = 0.5 - f.offset_volts / (8. * f.volts_per_div);
        if (0. ..=1.).contains(&zero) {
            self.draw_rect.draw_abs(cx, rectangle(plot.pos.x, plot.pos.y + plot.size.y * zero - 1., 9., 2.));
        }
        if let Some(t) = trigger.filter(|t| t.source == TriggerSource::Channel(f.channel) && t.sweep != TriggerSweep::FreeRun) {
            let level = 0.5 - (t.level_volts + f.offset_volts) / (8. * f.volts_per_div);
            if (0. ..=1.).contains(&level) {
                self.draw_rect.color = self.trigger_color;
                let y = plot.pos.y + (plot.size.y * level).clamp(3., plot.size.y - 3.);
                let right = plot.pos.x + plot.size.x;
                self.draw_rect.draw_abs(cx, rectangle(right - 14., y - pixel, 14., 2. * pixel));
                self.draw_rect.draw_abs(cx, rectangle(right - 4., y - 3., 4., 6.));
            }
        }
    }

}

#[derive(Clone, Copy, PartialEq)]
struct SwipeContext {
    layout: ChannelLayout,
    enabled: [bool; 4],
    view_groups: [u8; 4],
    presets: [Preset; 4],
    sets: [SwipeSet; 4],
    focus: bool,
}

impl SwipeContext {
    fn new(state: &Instrument) -> Self {
        Self { layout: state.channel_layout, enabled: state.display_mask().unwrap_or([false; 4]),
            view_groups: state.view_groups, presets: CHANNELS.map(|ch| state.preset(ch)), sets: state.swipe_sets, focus: state.focus }
    }
}

#[derive(Clone, Copy)]
enum SwipePhase { Pending, Vertical, Dragging, Settle { start: Instant, from: f64, to: f64 } }

#[derive(Clone, Copy)]
struct PaneSwipe {
    context: SwipeContext,
    viewport: Rect,
    pane: Rect,
    index: usize,
    digit: Option<DigitId>,
    start: Vec2d,
    pos: Vec2d,
    last_motion: Instant,
    speed: f64,
    fraction: f64, // positive brings the previous picture in from the left
    phase: SwipePhase,
}

impl PaneSwipe {
    fn move_to(&mut self, pos: Vec2d) -> bool {
        let now = Instant::now();
        let dx = pos.x - self.pos.x;
        if dx.abs() > 0.5 {
            let elapsed = now.saturating_duration_since(self.last_motion).as_secs_f64().max(0.008);
            self.speed = dx / elapsed;
            self.last_motion = now;
        }
        let delta = pos - self.start;
        self.pos = pos;
        let mut engaged = false;
        if matches!(self.phase, SwipePhase::Pending) {
            if delta.x.abs() >= 8.0 && delta.x.abs() >= 1.2 * delta.y.abs() {
                self.phase = SwipePhase::Dragging;
                engaged = true;
            } else if delta.y.abs() >= 8.0 && delta.y.abs() >= 1.2 * delta.x.abs() {
                self.phase = SwipePhase::Vertical;
            }
        }
        if matches!(self.phase, SwipePhase::Dragging) { self.fraction = (delta.x / self.pane.size.x).clamp(-1.0, 1.0); }
        engaged
    }

    fn neighbor(&self) -> Preset {
        self.context.sets[self.index].neighbor(self.context.presets[self.index], self.fraction < 0.0)
    }

    fn pictures(&self, pixel: f64) -> [(Rect, Preset); 2] {
        let width = self.pane.size.x;
        let shift = (width * self.fraction / pixel).round() * pixel;
        let next = shift + if self.fraction < 0.0 { width } else { -width };
        let moved = |offset| rectangle(self.pane.pos.x + offset, self.pane.pos.y, width, self.pane.size.y);
        [(moved(shift), self.context.presets[self.index]), (moved(next), self.neighbor())]
    }

    /// The view the finger has reached and its place in the set.
    fn caption(&self) -> String {
        let set = &self.context.sets[self.index];
        let view = if self.fraction.abs() < 0.5 { self.context.presets[self.index] } else { self.neighbor() };
        let place = set.position(view).map_or_else(|| "–".to_owned(), |at| (at + 1).to_string());
        format!("{place}/{}   {}", set.views().len(), view.label())
    }

    fn release(&mut self, now: Instant, cancelled: bool) {
        let distance = self.fraction.abs() * self.pane.size.x;
        let flick = distance >= 26.0 && self.speed.abs() >= 340.0
            && self.speed.signum() == self.fraction.signum()
            && now.saturating_duration_since(self.last_motion).as_millis() <= 100;
        let to = if !cancelled && (self.fraction.abs() >= 0.18 || flick) { self.fraction.signum() } else { 0.0 };
        self.phase = SwipePhase::Settle { start: now, from: self.fraction, to };
    }
}

struct PlotReadings {
    meters: [Option<(String, String)>; 4],
    meter_driver: Option<Channel>,
    meter_functions: [Option<crate::component_meter::Mode>; 4],
    phase_inputs: [[Channel; 2]; 4],
    math: [crate::math_channel::MathConfig; 4],
    filters: [Option<String>; 4],
    frames: [Option<Arc<Frame>>; 4],
    spectra: [Option<Arc<crate::spectrum::Spectrum>>; 4],
    trends: [Option<MeterTrend>; 4],
    presets: [Preset; 4],
    /// The channel that carries each overlay of a channel's pane.
    overlays: [[Option<usize>; PaneOverlay::ALL.len()]; 4],
    logic: SharedLogic,
    horizontal: Option<(f64, f64)>,
    active: usize,
    multiple: bool,
    overlays_visible: bool,
    cursor: Option<CursorOverlay>,
    depth: f64,
    status: String,
    trigger: Option<crate::TriggerSettings>,
}

impl DsoPlot {
    pub(crate) fn screen_swipe(&self) -> Option<crate::screen_sync::Slide> {
        self.swipe.and_then(|s| match s.phase {
            SwipePhase::Dragging | SwipePhase::Settle { .. } => Some(crate::screen_sync::Slide::new(s.index, s.fraction, match s.phase {
                SwipePhase::Settle { to, .. } if to > 0. => 2,
                SwipePhase::Settle { to, .. } if to < 0. => 3,
                SwipePhase::Settle { .. } => 1,
                _ => 0,
            })),
            _ => None,
        }).or(self.peer_swipe)
    }

    pub(crate) fn clear_peer_swipe(&mut self, cx: &mut Cx) {
        if self.peer_swipe.take().is_some() { self.area.redraw(cx); }
    }

    pub(crate) fn apply_screen_swipe(&mut self, cx: &mut Cx, slide: Option<crate::screen_sync::Slide>) {
        if self.peer_swipe != slide || self.swipe.is_some() {
            self.swipe = None;
            self.peer_swipe = slide;
            self.area.redraw(cx);
        }
    }

    pub fn start_swipe(&mut self, cx: &mut Cx, pos: Vec2d, digit: Option<DigitId>) {
        if self.swipe.is_some() || self.cursor_drag.is_some() { return; }
        let Some(&(pane, group, first)) = self.panes.iter().flatten().find(|(rect, _, _)| rect.contains(pos)) else { return; };
        let viewport = self.area.rect(cx);
        let state = cx.get_global::<Instrument>();
        let context = SwipeContext::new(state);
        let index = (0..4).find(|&i| group & (1 << i) != 0 && self.channel_targets[i].is_some_and(|t| t.hit(pos, state.overlays_visible))).unwrap_or(first);
        if !context.enabled[index] { return; }
        if context.presets[first] != Preset::Wave(RenderMode::Multimeter) && first == index && index == state.selected_channel().index() {
            if let Some(digit) = digit {
                if self.start_cursor_drag(state, pane, viewport, pos, digit) { return; }
            }
        }
        self.clear_peer_swipe(cx);
        self.swipe = Some(PaneSwipe { context, viewport, pane, index, digit,
            start: pos, pos, fraction: 0.0, speed: 0.0, last_motion: Instant::now(), phase: SwipePhase::Pending });
    }

    pub fn move_swipe(&mut self, cx: &mut Cx, pos: Vec2d, digit: Option<DigitId>) {
        if self.move_cursor_drag(cx, pos, digit) { return; }
        if let Some(s) = self.swipe.as_mut().filter(|s| s.digit == digit) {
            if s.move_to(pos) { cx.get_global::<Instrument>().focus_pane_channel(CHANNELS[s.index]); }
            if matches!(s.phase, SwipePhase::Dragging) { self.area.redraw(cx); }
        }
    }

    pub fn finish_swipe(&mut self, cx: &mut Cx, pos: Vec2d, digit: Option<DigitId>, cancelled: bool, tap: bool) -> bool {
        // Some platforms coalesce the final move into the release.
        if !cancelled { self.move_swipe(cx, pos, digit); }
        let on_cursor = self.cursor_drag.is_some_and(|drag| Some(drag.digit) == digit);
        if self.end_cursor_drag(digit) { return !(tap && on_cursor); }
        let Some(s) = self.swipe.as_mut() else { return false; };
        if s.digit != digit { return true; }
        match s.phase {
            SwipePhase::Dragging => { s.release(Instant::now(), cancelled); self.area.redraw(cx); true }
            SwipePhase::Pending => {
                let gesture = *s;
                self.swipe = None;
                if !tap { return false; }
                let state = cx.get_global::<Instrument>();
                if let Some(seq) = crate::usb_strip::hit(&self.usb_targets, gesture.start) {
                    state.select_usb_packet(seq, true);
                    return true;
                }
                let ch = CHANNELS[gesture.index];
                let primary = self.panes.iter().flatten()
                    .find(|(r, _, _)| r.contains(gesture.start)).map(|(_, _, first)| *first);
                let band = match self.channel_targets[gesture.index] {
                    Some(ChannelTarget::Band(r)) => r,
                    _ => gesture.pane,
                };
                let pressed = Self::multimeter_hit(band, gesture.start);
                let hit = primary.is_some_and(|i| state.preset(CHANNELS[i]) == Preset::Wave(RenderMode::Multimeter))
                    && state.overlays_visible && pressed.is_some() && pressed == Self::multimeter_hit(band, pos);
                let focused = state.focus_pane_channel(ch);
                if hit {
                    state.pending_plot_tap = None;
                    use crate::component_meter::Mode;
                    let funcs = [None, Some(Mode::Resistance), Some(Mode::Continuity), Some(Mode::Diode),
                        Some(Mode::Capacitance), Some(Mode::Impedance)];
                    match pressed.and_then(|slot| funcs.get(slot)) {
                        Some(func) => { let _ = state.select_pane_meter(ch, *func); }
                        None if state.driving_meter_pane() == Some(ch) => state.fixture.stop(),
                        None => { let _ = state.expand_pane_meter(ch); }
                    }
                }
                if focused { self.area.redraw(cx); }
                hit
            }
            SwipePhase::Vertical => { self.swipe = None; true }
            SwipePhase::Settle { .. } => true,
        }
    }

    pub fn scroll_swipe(&mut self, cx: &mut Cx, e: &ScrollEvent, accept: bool) {
        // Native trackpad deltas describe scrolling the viewport. Move the
        // picture in the opposite direction and ignore the OS momentum tail.
        match e.phase {
            ScrollPhase::Began if accept && !e.handled_x.get() => self.start_swipe(cx, e.abs, None),
            ScrollPhase::Began | ScrollPhase::Changed | ScrollPhase::Ended => {}
            _ => return,
        }
        if let Some(s) = self.swipe.filter(|s| s.digit.is_none() && !matches!(s.phase, SwipePhase::Settle { .. })) {
            let pos = s.pos - e.scroll;
            self.move_swipe(cx, pos, None);
            if self.swipe.is_some_and(|s| matches!(s.phase, SwipePhase::Dragging)) { e.handled_x.set(true); }
            if e.phase == ScrollPhase::Ended { self.finish_swipe(cx, pos, None, false, false); }
        }
    }

    pub fn cancel_swipe(&mut self, cx: &mut Cx) {
        self.navigation = Default::default();
        self.cancel_plot_gesture(cx);
    }

    fn cancel_plot_gesture(&mut self, cx: &mut Cx) {
        self.cursor_drag = None;
        self.bench_drag = None;
        if self.swipe.take().is_some() | self.peer_swipe.take().is_some() { self.area.redraw(cx); }
    }

    pub fn tick_swipe(&mut self, cx: &mut Cx) -> bool {
        self.flush_navigation(cx);
        self.flush_bench_drag(cx, false);
        let Some(s) = self.swipe.as_mut() else { return self.peer_swipe.is_some_and(|p| p.position != 0); };
        let viewport = self.area.rect(cx);
        let instrument = cx.get_global::<Instrument>();
        let redirected = matches!(s.phase, SwipePhase::Dragging | SwipePhase::Settle { .. })
            && instrument.selected_channel() != CHANNELS[s.index];
        if redirected || viewport != s.viewport || SwipeContext::new(instrument) != s.context {
            self.swipe = None;
            return true;
        }
        match s.phase {
            SwipePhase::Pending | SwipePhase::Vertical => false,
            SwipePhase::Dragging => s.fraction != 0.0,
            SwipePhase::Settle { start, from, to } => {
                let t = (start.elapsed().as_secs_f64() / 0.21).min(1.0);
                s.fraction = to + (from - to) * (1.0 - t).powi(3);
                if t >= 1.0 {
                    if to != 0.0 { instrument.set_preset(CHANNELS[s.index], s.neighbor()); }
                    self.swipe = None;
                }
                true
            }
        }
    }

    fn draw_channel_focus(&mut self, cx: &mut Cx2d, pane: Rect, channel: Channel, pixel: f64) {
        let ink = self.channel_colors(channel).0;
        self.draw_rect.color = self.surface_color * 0.32 + ink * 0.68;
        let Rect { pos, size } = pane;
        self.draw_rect.begin_many_instances(cx);
        for edge in [
            rectangle(pos.x, pos.y, size.x, pixel),
            rectangle(pos.x, pos.y + size.y - pixel, size.x, pixel),
            rectangle(pos.x, pos.y + pixel, pixel, size.y - 2.0 * pixel),
            rectangle(pos.x + size.x - pixel, pos.y + pixel, pixel, size.y - 2.0 * pixel),
        ] {
            self.draw_rect.draw_abs(cx, edge);
        }
        self.draw_rect.end_many_instances(cx);
    }

    fn waves(&mut self, cx: &mut Cx2d, plot: Rect, pixel: f64, group: u8, primary: usize, mode: RenderMode, data: &PlotReadings) {
        let overlay = group.count_ones() > 1;
        // Members of a pane keep their own time-domain views.
        let modes: [RenderMode; 4] = std::array::from_fn(|i| match member_preset(data.presets[i], Preset::Wave(mode)) {
            Preset::Wave(own) if i != primary => own,
            _ => mode,
        });
        let sampled = self.appearance.color_grade || self.appearance.sample_dots;
        let mut fronts = [FrontStroke::Hidden; 4];
        // Draw independent histories before the full-resolution live front edges.
        for i in (0..4).filter(|&i| group & (1 << i) != 0) {
            if let Some(f) = data.frames[i].as_deref() {
                let mode = modes[i];
                if matches!(mode, RenderMode::Waterfall | RenderMode::Surface) {
                    self.draw_history(cx, plot, f, pixel, data.depth, mode == RenderMode::Surface, overlay);
                } else if mode == RenderMode::Phosphor || sampled && mode == RenderMode::Trace {
                    let duration = self.appearance.duration(mode);
                    fronts[i] = self.phosphor_layer(cx, plot, f, pixel, duration);
                }
            }
        }
        for i in (0..4).filter(|&i| i != primary).chain(std::iter::once(primary)).filter(|&i| group & (1 << i) != 0) {
            let Some(f) = data.frames[i].as_deref() else { continue; };
            let ink = self.waveform_colors(CHANNELS[i]).0;
            let mode = modes[i];
            if uses_live_trace(mode, overlay) {
                self.live_trace(cx, plot, f, pixel, ink);
            } else if mode == RenderMode::Phosphor {
                self.draw_front(cx, plot, f, pixel, ink, fronts[i]);
            }
            if data.overlays_visible { self.markers(cx, plot, pixel, f, data.trigger); }
        }
    }

    fn picture(&mut self, cx: &mut Cx2d, plot: Rect, pixel: f64, group: u8, primary: usize, preset: Preset, at_origin: bool, data: &PlotReadings) {
        let frame = data.frames[primary].as_deref();
        let record = self.history_record.map_or_else(String::new, |id| format!("  Record {id}"));
        let label = |i: usize| {
            let filter = data.filters[i].as_ref().map_or_else(String::new, |f| format!(" {f}"));
            format!("CH{}{}{filter}{record}", CHANNELS[i].number(), if data.multiple && i == data.active { " active" } else { "" })
        };
        let member_count = group.count_ones() as usize;
        if preset.shares_spectra() {
            // One grid carries every member's spectrum. The first with a result leads.
            let lead = std::iter::once(primary).chain((0..4).filter(|&i| group & (1 << i) != 0)).find(|&i| data.spectra[i].is_some()).unwrap_or(primary);
            let others = Self::shared_spectra(group, lead, data);
            let Preset::Wave(mode) = preset else { unreachable!() };
            self.spectrum_plot(cx, plot, pixel, mode, data.depth, data.frames[lead].as_deref(), data.spectra[lead].as_deref(), &data.status,
                CHANNELS[lead], &label(lead), at_origin, data.overlays_visible, others);
            if member_count > 1 && data.overlays_visible {
                let entries: Vec<_> = (0..4).filter(|&i| i != lead && group & (1 << i) != 0).map(|i| {
                    let peak = others[i].and_then(|(_, s)| s.peak_hz.zip(s.peak_dbv));
                    let peak = peak.map_or_else(|| "waiting".to_owned(), |(f, db)| format!("{}  {db:.1} dBV", spectrum_plot::hz(f, 4)));
                    Entry { text: format!("CH{}  {peak}", i + 1), ink: self.channel_colors(CHANNELS[i]).0, channel: Some(i) }
                }).collect();
                self.legend(cx, plot, plot.pos.y + 32., 22., plot.pos.y + 30., &entries);
            }
            return;
        }
        // A spectrogram has one calibrated scalar per pixel. Give each input
        // its own labeled band rather than mixing unrelated dBV histories.
        if !preset.is_wave() {
            for (row, i) in (0..4).filter(|&i| group & (1 << i) != 0).enumerate() {
                let band = pane_rect(plot, ChannelLayout::Rows, row, member_count, pixel);
                if member_count > 1 {
                    self.channel_targets[i] = Some(ChannelTarget::Band(band));
                    cx.begin_turtle(Walk::abs_rect(band), Layout { clip_x: true, clip_y: true, ..Layout::default() });
                }
                let ch = CHANNELS[i];
                match preset {
                    Preset::Wave(RenderMode::Phase) if data.math[i].enabled => self.math_plot(cx, band, pixel, i, data.math[i], &data.frames,
                        data.overlays_visible, false, at_origin && row == 0),
                    Preset::Wave(RenderMode::Phase) => self.phase_plot(cx, band, pixel, i, data.phase_inputs[i], &data.frames,
                        data.overlays_visible, false, at_origin && row == 0),
                    Preset::Wave(RenderMode::Multimeter) => {
                        let (value, note) = data.meters[i].as_ref().map_or(("—", "Waiting for inputs"),
                            |(v, n)| (v.as_str(), n.as_str()));
                        self.multimeter_pane(cx, band, pixel, ch, data.meter_functions[i], value, note,
                            self.channel_colors(ch).0, data.meter_driver == Some(ch), data.overlays_visible);
                    }
                    Preset::Meter => self.meter_pane(cx, band, pixel, data.frames[i].as_deref(), data.trends[i].as_ref(),
                        &label(i), self.channel_colors(ch).0, !data.multiple, at_origin && row == 0, data.overlays_visible),
                    Preset::Wave(mode) => self.spectrum_plot(cx, band, pixel, mode, data.depth, data.frames[i].as_deref(),
                        data.spectra[i].as_deref(), &data.status, ch, &label(i), at_origin && row == 0, data.overlays_visible, Default::default()),
                }
                if member_count > 1 {
                    if row > 0 {
                        self.draw_rect.color = self.axis_color;
                        self.draw_rect.draw_abs(cx, rectangle(band.pos.x, band.pos.y, band.size.x, pixel));
                    }
                    cx.end_turtle();
                }
            }
            return;
        }
        let Preset::Wave(mode) = preset else { unreachable!() };
        self.grid(cx, plot, pixel);
        self.waves(cx, plot, pixel, group, primary, mode, data);
        self.draw_rect.end_many_instances(cx);
        let (named, bottom) = self.pane_overlays(cx, plot, pixel, primary, data);
        if let Some(cursor) = data.cursor.filter(|o| o.channel.index() == primary) {
            self.draw_cursors(cx, plot, pixel, cursor, at_origin);
        }
        if !data.overlays_visible {
            let has_real_frame = (0..4).any(|i| {
                group & (1 << i) != 0
                    && data.frames[i].as_deref().is_some_and(|f| !f.synthetic_warmup)
            });
            if !has_real_frame {
                self.empty_notice(cx, plot, at_origin, if data.status.is_empty() { "Waiting for waveform" } else { &data.status });
            }
            return;
        }
        let label = label(primary);
        let missing = if frame.is_none() && data.status.is_empty() { format!("{label} awaiting waveform") } else { data.status.clone() };
        if (self.appearance.color_grade || self.appearance.sample_dots) && matches!(mode, RenderMode::Trace | RenderMode::Phosphor) && frame.is_some_and(|f| !f.synthetic_warmup) {
            self.grade_legend(cx, plot, primary);
        }
        let mut entries: Vec<_> = (0..4).filter(|&i| i != primary && group & (1 << i) != 0).map(|i| {
            let scale = data.frames[i].as_ref().map_or_else(|| "waiting".to_owned(), |f| format!("{}/div", amount(f.volts_per_div, 2, f.unit)));
            Entry { text: format!("CH{}  {scale}", i + 1), ink: self.channel_colors(CHANNELS[i]).0, channel: Some(i) }
        }).collect();
        entries.extend(named);
        // A low pane has room for one row over its traces.
        let y = (bottom - 24.).min(plot.pos.y + plot.size.y - 42.);
        let top = (Self::readout_line(plot, at_origin).0.y + 21.).max(if plot.size.y < 260. { y } else { f64::MIN });
        let bottom = self.legend(cx, plot, y, -22., top, &entries).min(bottom);
        self.annotations(cx, plot, mode, frame, &missing, &label, at_origin, bottom);
    }


}

impl Widget for DsoPlot {
    fn handle_event(&mut self, _cx: &mut Cx, _event: &Event, _scope: &mut Scope) {}

    fn draw_walk(&mut self, cx: &mut Cx2d, _scope: &mut Scope, walk: Walk) -> DrawStep {
        let rect = cx.walk_turtle_with_area(&mut self.area, walk);
        if let Some((appearance,theme))=cx.get_global_ref::<Instrument>().map(|s| (s.appearance,s.theme)) {self.appearance=appearance;self.apply_plot_theme(cx, theme);}
        if self.meter_history_only {
            if let Some(s) = cx.get_global_ref::<Instrument>() {
                if let Some(ch) = s.fixture.voltage_input {
                    self.trace_weight = s.trace_weight;
                    self.trace_overrides = s.trace_colors;
                    self.history_record = None;
                    let trend = MeterTrend::read(&s.meter_history[ch.index()], Instant::now());
                    let color = self.channel_colors(ch).0;
                    let pixel = 1. / cx.current_dpi_factor().max(1.);
                    self.draw_rect.color = self.surface_color;
                    self.draw_rect.draw_abs(cx, rect);
                    self.meter_chart(cx, rect, pixel, trend.as_ref(), color);
                }
            }
            return DrawStep::done();
        }
        if self.raw_inspection { self.draw_raw_record(cx, rect); return DrawStep::done(); }
        if self.preview_kind != 0 {
            let (lo, hi) = cx.turtle_ancestor_clip();
            let slot = (rect, Rect { pos: lo, size: hi-lo });
            self.preview.moved |= self.preview_slot.replace(slot) != Some(slot);
            if !self.detached_preview { self.draw_preview(cx, rect); }
            return DrawStep::done();
        }
        if rect.size.x < 100. || rect.size.y < 55. { return DrawStep::done(); }
        let pixel = 1. / cx.current_dpi_factor().max(1.);
        let Some(state) = cx.get_global_ref::<Instrument>() else { return DrawStep::done(); };
        self.trace_weight = state.trace_weight;
        self.wave_zoom = state.wave_zoom;
        self.history_record = state.history_record();
        self.bench = BenchView::read(state);
        let bench = self.bench;
        // The panes below the signals have the whole width, so every time axis is the same.
        let (rect, [math_pane, spectrum_pane]) = bench.map_or((rect, [None; 2]), |b| b.split(rect, pixel));
        let context = SwipeContext::new(state);
        let enabled = context.enabled;
        let layout = context.layout;
        let modes = state.channel_modes;
        let active = usize::from(state.selected_channel().number() - 1);
        let (groups, count) = pane_groups(enabled, context.view_groups);
        let slide = self.swipe.filter(|s| s.context == context && s.viewport == rect && s.fraction != 0.0).or_else(|| {
            let peer = self.peer_swipe.filter(|s| s.position != 0)?;
            let index = usize::from(peer.channel);
            let k = groups[..count].iter().position(|group| group & (1 << index) != 0)?;
            let pane = pane_rect(rect, layout, k, count, pixel);
            Some(PaneSwipe { context, viewport: rect, pane, index, digit: None, start: pane.pos, pos: pane.pos,
                last_motion: Instant::now(), speed: 0., fraction: peer.fraction(), phase: SwipePhase::Dragging })
        });
        let mut panes = [None; 4];
        let mut visible = [(Preset::Meter, Preset::Meter); 4];
        for (k, &group) in groups[..count].iter().enumerate() {
            let plot = pane_rect(rect, layout, k, count, pixel);
            let primary = state.pane_primary(group);
            panes[k] = Some((plot, group, primary));
            let moving = slide.filter(|s| group & (1 << s.index) != 0);
            let current = context.presets[moving.map_or(primary, |s| s.index)];
            let preview = moving.map_or(current, |s| s.neighbor());
            for i in 0..4 {
                if group & (1 << i) != 0 { visible[i] = (current, if spectrum_pane.is_some() { Preset::Wave(RenderMode::Spectrum) } else { preview }); }
            }
        }
        let frames = if self.history_record.is_some() { state.display_frames() } else { state.plot_frames() };
        self.panes=panes;
        let now = Instant::now();
        let trends = std::array::from_fn(|i| {
            let (current, preview) = visible[i];
            if !enabled[i] || (current != Preset::Meter && preview != Preset::Meter) { return None; }
            let end = if self.history_record.is_some() { frames[i].as_ref()?.received_at } else { now };
            MeterTrend::read(&state.meter_history[i], end)
        });
        let mut spectra = [None, None, None, None];
        for i in 0..4 {
            let (current, preview) = visible[i];
            let visible = |p| current == Preset::Wave(p) || preview == Preset::Wave(p);
            let live = enabled[i] && frames[i].is_some();
            // A view swiped away keeps its histories: swiping back reuses their textures, whose
            // deposits age out by their own stamps (Infinite keeps compatible ones). Only a
            // channel that stops drawing lets them go.
            if !live {
                self.live_records[i] = None;
                self.phosphor[i] = None;
                self.waterfall_history[i] = None;
                self.spectrum_history[i] = None;
            } else if state.shown_overlay(CHANNELS[i], PaneOverlay::Fft) || visible(RenderMode::Spectrum) || visible(RenderMode::SpectrumScroll) || visible(RenderMode::SpectrumFlyout) {
                spectra[i] = frames[i].as_ref().and_then(|frame| state.spectrum_for(frame));
            }

        }
        let status = plot_status_for_frames(&frames, self.history_record, state.status());
        let meters = std::array::from_fn(|i| {
            let meter = Preset::Wave(RenderMode::Multimeter);
            (enabled[i] && (visible[i].0 == meter || visible[i].1 == meter))
                .then(|| state.pane_meter_readout(CHANNELS[i], state.meter_functions[i]))
        });
        let overlays = CHANNELS.map(|ch| PaneOverlay::ALL.map(|kind| state.overlay_carrier(ch, kind)));
        let logic = CHANNELS.iter().any(|&ch| state.shown_overlay(ch, PaneOverlay::Logic)).then(|| state.capture.as_ref().map(|c| c.logic())).flatten();
        let data = PlotReadings { presets: context.presets, overlays, logic, horizontal: state.snapshot.as_ref().and_then(|s| s.setup.horizontal), meters, meter_driver: state.driving_meter_pane(), meter_functions: state.meter_functions, phase_inputs: state.phase_inputs, math: CHANNELS.map(|ch| { let math = state.math(ch); crate::math_channel::MathConfig { enabled: math.enabled && bench.is_none(), ..math } }), filters: CHANNELS.map(|ch| state.prefilter_badge(ch)), frames, spectra, trends, active, multiple: enabled.iter().filter(|v| **v).count() > 1, status,
            overlays_visible: state.overlays_visible, cursor: state.active_cursor(),
            depth: state.waterfall_depth, trigger: state.trigger_menu.then(|| state.trigger()).flatten() };
        for i in 0..4 {
            let (current, preview) = visible[i];
            let scroll = Preset::Wave(RenderMode::SpectrumScroll);
            if !enabled[i] || data.frames[i].is_none() { self.scroll_history[i] = None; }
            else if current != scroll && preview != scroll {
                if let Some(id) = self.scroll_history[i].as_mut().and_then(|h| h.suspend(cx)) {
                    let vars = &mut self.draw_spectrogram.draw_vars;
                    if vars.texture_slots[0].as_ref().is_some_and(|t| t.texture_id() == id) { vars.empty_texture(0); }
                }
            }
        }
        self.channel_targets = [None; 4];
        self.usb_targets.clear();
        if count == 0 {
            cx.get_global::<Instrument>().graded_acquisitions = [0; 4];
            self.grid(cx, rect, pixel);
            self.draw_rect.end_many_instances(cx);
            if data.overlays_visible { self.annotations(cx, rect, modes[active], None, &data.status, "", bench.is_none(), f64::INFINITY); }
            else { self.empty_notice(cx, rect, bench.is_none(), if data.status.is_empty() { "Waiting for waveform" } else { &data.status }); }
            return DrawStep::done();
        }
        if count > 1 { self.paint_surface(cx, rect); }
        for (plot, group, primary) in panes.into_iter().flatten() {
            if count > 1 { cx.begin_turtle(Walk::abs_rect(plot), Layout { clip_x: true, clip_y: true, ..Layout::default() }); }
            let at_origin = plot.pos == rect.pos && bench.is_none();
            if let Some(swipe) = slide.filter(|s| s.pane == plot) {
                // Slide the two live renderers within this pane. Keep their full
                // dimensions so projection and acquisition histories stay stable.
                for (page, preset) in swipe.pictures(pixel) {
                    let exposed = page.clip((plot.pos, plot.pos + plot.size));
                    if exposed.size.x <= 0.0 { continue; }
                    cx.push_clip_rect(exposed);
                    self.picture(cx, page, pixel, group, swipe.index, preset, at_origin, &data);
                    cx.pop_clip_rect();
                }
                let caption = swipe.caption();
                let width = Self::text_width(&self.draw_readout, cx, &caption);
                let ink = self.channel_colors(CHANNELS[swipe.index]).0;
                let ink = std::mem::replace(&mut self.draw_readout.color, ink);
                self.annotation(cx, plot.pos + dvec2((plot.size.x - width) * 0.5, plot.size.y - 30.0), &caption, width, true);
                self.draw_readout.color = ink;
            } else {
                let preset = context.presets[primary];
                // The bench's X–Y picture is the selected channel's; its math trace has a pane.
                let group = if bench.is_some() && preset == Preset::Wave(RenderMode::Phase) { 1 << primary } else { group };
                self.picture(cx, plot, pixel, group, primary, preset, at_origin, &data);
                if let Some(bench) = bench.filter(|_| preset.is_wave()) {
                    self.draw_references(cx, plot, pixel, group, primary, &data.frames);
                    self.draw_trigger_tag(cx, bench, plot, pixel, group, &data.frames);
                }
            }
            if count > 1 {
                self.draw_rect.color = self.axis_color;
                if plot.pos.x > rect.pos.x { self.draw_rect.draw_abs(cx, rectangle(plot.pos.x, plot.pos.y, pixel, plot.size.y)); }
                if plot.pos.y > rect.pos.y { self.draw_rect.draw_abs(cx, rectangle(plot.pos.x, plot.pos.y, plot.size.x, pixel)); }
                cx.end_turtle();
            }
            // One pane that has the whole canvas needs no outline.
            if group & (1 << active) != 0 && (bench.is_none() || count > 1) {
                // An overlay shares its waveform or spectrum area. Other groups have
                // one band per channel. The outline stays stationary during swipes.
                let bounds = if context.presets[primary].is_wave() || context.presets[primary].shares_spectra() {
                    plot
                } else {
                    let earlier = group & ((1 << active) - 1);
                    pane_rect(plot, ChannelLayout::Rows, earlier.count_ones() as usize, group.count_ones() as usize, pixel)
                };
                self.draw_channel_focus(cx, bounds, CHANNELS[active], pixel);
            }
        }
        if let (Some(pane), Some(config)) = (math_pane, bench.and_then(|b| b.math)) {
            self.math_plot(cx, pane, pixel, crate::desktop_actions::MATH_VIEW.index(), config, &data.frames, data.overlays_visible, false, false);
        }
        if let Some(pane) = spectrum_pane {
            self.picture(cx, pane, pixel, 1 << active, active, Preset::Wave(RenderMode::Spectrum), false, &data);
        }
        for pane in [math_pane, spectrum_pane].into_iter().flatten() {
            self.draw_rect.color = self.axis_color;
            self.draw_rect.draw_abs(cx, rectangle(pane.pos.x, pane.pos.y, pane.size.x, pixel));
        }
        let state = cx.get_global::<Instrument>();
        state.graded_epoch = self.appearance.phosphor_epoch;
        state.graded_acquisitions = std::array::from_fn(|i|
            self.phosphor[i].as_ref().filter(|h| h.epoch == self.appearance.phosphor_epoch).map_or(0, |h| h.observations));
        DrawStep::done()
    }
}

impl DsoPlot {
    pub fn clear_channel(&mut self, i: usize) {
        self.phase_records[i] = None;
        self.math_records[i] = None;
        self.live_records[i] = None;
        self.phosphor[i] = None;
        self.waterfall_history[i] = None;
        self.spectrum_history[i] = None;
        self.scroll_history[i] = None;
        self.fft_inks[i] = None;
        self.logic_lanes[i] = Default::default();
    }

    pub fn set_trace_colors(&mut self, colors: [Option<Vec4f>; 4]) { self.trace_overrides = colors; }
}


#[cfg(test)]
mod pane_tests {
    use super::*;

    #[test]
    fn hidden_channel_labels_stop_targeting_but_visible_fft_and_meter_bands_still_focus() {
        let rect = rectangle(8.0, 12.0, 90.0, 24.0);
        let pos = dvec2(40.0, 20.0);
        assert!(ChannelTarget::Label(rect).hit(pos, true));
        assert!(!ChannelTarget::Label(rect).hit(pos, false));
        assert!(ChannelTarget::Band(rect).hit(pos, false));
        assert!(!ChannelTarget::Band(rect).hit(dvec2(41.0, 40.0), false));
    }

    #[test]
    fn horizontal_swipes_lock_cancel_reverse_and_wrap() {
        let pane = rectangle(0.0, 0.0, 300.0, 200.0);
        let context = SwipeContext { layout: ChannelLayout::Rows, enabled: [true; 4], view_groups: [0, 0, 2, 3],
            presets: [Preset::Meter; 4], sets: [SwipeSet::new(&Preset::ALL).unwrap(); 4], focus: true };
        let initial = PaneSwipe { context, viewport: pane, pane, index: 1, digit: None, start: dvec2(150.0, 75.0),
            pos: dvec2(150.0, 75.0), fraction: 0.0, speed: 0.0, last_motion: Instant::now(), phase: SwipePhase::Pending };
        let now = Instant::now();
        let mut drag = initial;
        assert!(!drag.move_to(dvec2(152.0, 75.0)));
        assert!(drag.move_to(dvec2(135.0, 80.0)));
        assert_eq!(drag.neighbor(), Preset::Wave(RenderMode::Phase));
        drag.release(now, false);
        assert!(matches!(drag.phase, SwipePhase::Settle { to: 0.0, .. }));
        let mut drag = initial;
        assert!(drag.move_to(dvec2(220.0, 75.0)));
        assert_eq!(drag.neighbor(), Preset::Wave(RenderMode::SpectrumFlyout));
        assert!(!drag.move_to(dvec2(-400.0, 100.0)));
        assert_eq!(drag.fraction, -1.0);
        drag.release(now, false);
        assert!(matches!(drag.phase, SwipePhase::Settle { to: -1.0, .. }));
        let mut drag = initial;
        drag.move_to(dvec2(154.0, 95.0));
        drag.move_to(dvec2(230.0, 95.0));
        assert!(matches!(drag.phase, SwipePhase::Vertical));
        assert_eq!(drag.fraction, 0.0);
    }

    #[test]
    fn pane_swipes_visit_only_the_channels_own_set_in_its_order() {
        let pane = rectangle(0.0, 0.0, 300.0, 200.0);
        let order = [Preset::Meter, Preset::Wave(RenderMode::Phase), Preset::Wave(RenderMode::Trace)];
        let mut sets = [SwipeSet::default(); 4];
        sets[1] = SwipeSet::new(&order).unwrap();
        let mut context = SwipeContext { layout: ChannelLayout::Rows, enabled: [true; 4], view_groups: [0, 1, 2, 3],
            presets: [order[0]; 4], sets, focus: true };
        let mut seen = Vec::new();
        for dx in [-200.0, -200.0, -200.0, 200.0, 200.0] {
            let mut swipe = PaneSwipe { context, viewport: pane, pane, index: 1, digit: None, start: dvec2(150.0, 75.0),
                pos: dvec2(150.0, 75.0), fraction: 0.0, speed: 0.0, last_motion: Instant::now(), phase: SwipePhase::Pending };
            assert!(swipe.move_to(dvec2(150.0 + dx, 75.0)));
            context.presets[1] = swipe.neighbor();
            seen.push(swipe.caption());
        }
        assert_eq!(seen, ["2/3   X–Y · Math", "3/3   Trace", "1/3   DC meter", "3/3   Trace", "2/3   X–Y · Math"]);
        assert_eq!(context.presets[1], order[1]);
    }

    #[test]
    fn short_flicks_require_recent_forward_motion_and_respect_cancellation() {
        let pane = rectangle(0.0, 0.0, 1024.0, 600.0);
        let context = SwipeContext { layout: ChannelLayout::Grid, enabled: [true; 4],
            view_groups: [0, 1, 2, 3], presets: [Preset::Meter; 4], sets: Default::default(), focus: true };
        let now = Instant::now();
        let swipe = PaneSwipe { context, viewport: pane, pane, index: 0, digit: None,
            start: dvec2(400.0, 280.0), pos: dvec2(362.0, 280.0), fraction: -38.0 / 1024.0,
            speed: -500.0, last_motion: now, phase: SwipePhase::Dragging };
        for (speed, age_ms, cancelled, target) in [
            (-500.0, 35, false, -1.0), (-100.0, 35, false, 0.0),
            (500.0, 35, false, 0.0), (-500.0, 180, false, 0.0), (-500.0, 35, true, 0.0)
        ] {
            let mut gesture = PaneSwipe { speed, ..swipe };
            gesture.release(now + std::time::Duration::from_millis(age_ms), cancelled);
            assert!(matches!(gesture.phase, SwipePhase::Settle { to, .. } if to == target));
        }
    }

    #[test]
    fn only_explicit_groups_share_panes_in_every_layout() {
        let rect = rectangle(7.0, 5.0, 1023.5, 600.0);
        let enabled = [true; 4];
        assert_eq!(pane_groups(enabled, [0, 1, 2, 3]), ([1, 2, 4, 8], 4));
        assert_eq!(pane_groups(enabled, [5, 5, 5, 5]), ([15, 0, 0, 0], 1));
        assert_eq!(pane_groups([false; 4], [3, 3, 3, 3]), ([0; 4], 0));
        // CH3 retains its group's position ahead of CH2, even with CH1 off.
        assert_eq!(pane_groups([false, true, true, false], [247, 8, 247, 12]), ([4, 2, 0, 0], 2));
        let ids = [247, 8, 247, 12];
        let (groups, n) = pane_groups(enabled, ids);
        assert_eq!(&groups[..n], &[5, 2, 8]);
        for layout in [ChannelLayout::Overlay, ChannelLayout::Rows, ChannelLayout::Columns, ChannelLayout::Grid] {
            assert_eq!(pane_rect(rect, layout, 0, 1, 0.5), rect);
            let cells: Vec<_> = (0..n).map(|i| pane_rect(rect, layout, i, n, 0.5)).collect();
            assert_eq!(cells.iter().map(|r| r.size.x * r.size.y).sum::<f64>(), rect.size.x * rect.size.y);
            if layout == ChannelLayout::Grid {
                assert_eq!(cells[2].pos.x, rect.pos.x);
                assert_eq!(cells[2].size.x, rect.size.x);
                assert_eq!(cells[2].pos.y, cells[0].pos.y + cells[0].size.y);
            }
            if layout == ChannelLayout::Overlay {
                assert_eq!(cells[0], rectangle(7.0, 5.0, 1023.5, 300.0));
            }
            for (i, a) in cells.iter().enumerate() {
                assert!(a.size.x > 0.0 && a.size.y > 0.0);
                for b in &cells[i + 1..] {
                    assert!(a.pos.x + a.size.x <= b.pos.x || b.pos.x + b.size.x <= a.pos.x ||
                        a.pos.y + a.size.y <= b.pos.y || b.pos.y + b.size.y <= a.pos.y);
                }
            }
        }
        let portrait = rectangle(0.0, 0.0, 400.0, 640.0);
        assert_eq!(pane_rect(portrait, ChannelLayout::Grid, 1, 2, 1.0), rectangle(0.0, 320.0, 400.0, 320.0));
    }

    #[test]
    fn grouped_swipe_translates_both_presets_across_the_same_pane() {
        let viewport = rectangle(0.0, 0.0, 1024.0, 600.0);
        let context = SwipeContext { layout: ChannelLayout::Columns, enabled: [true; 4], view_groups: [0, 3, 0, 3],
            presets: [Preset::Wave(RenderMode::Surface), Preset::Meter, Preset::Wave(RenderMode::SpectrumFlyout), Preset::Meter],
            sets: [SwipeSet::new(&Preset::ALL).unwrap(); 4], focus: true };
        let (groups, count) = pane_groups(context.enabled, context.view_groups);
        let pane = pane_rect(viewport, context.layout, 0, count, 1.0);
        let other = pane_rect(viewport, context.layout, 1, count, 1.0);
        assert_eq!(&groups[..count], &[5, 10]);
        let mut swipe = PaneSwipe { context, viewport, pane, index: 2, digit: None, start: dvec2(320.0, 76.0),
            pos: dvec2(320.0, 76.0), fraction: 0.0, speed: 0.0, last_motion: Instant::now(), phase: SwipePhase::Pending };
        assert!(swipe.move_to(dvec2(192.0, 76.0)));
        let [(current, preset), (incoming, next)] = swipe.pictures(1.0);
        assert_eq!(preset, Preset::Wave(RenderMode::SpectrumFlyout));
        assert_eq!(next, Preset::Meter);
        assert_eq!(current, rectangle(-128.0, 0.0, 512.0, 600.0));
        assert_eq!(incoming, rectangle(384.0, 0.0, 512.0, 600.0));
        swipe.fraction = -1.0;
        assert_eq!(swipe.pictures(1.0)[1], (pane, Preset::Meter));
        let mut committed = context;
        committed.presets[swipe.index] = next;
        assert_eq!(pane_groups(committed.enabled, committed.view_groups), (groups, count));
        assert_eq!(pane_rect(viewport, committed.layout, 1, count, 1.0), other);
        committed.view_groups = [0, 1, 2, 3];
        assert!(committed != swipe.context);
    }

    #[test]
    fn histories_advance_from_the_first_zero_line_through_the_first_hardware_record() {
        let mut cx = Cx::new(Box::new(|_, _| {}));
        let mut plot = cx.with_vm(|vm| {
            makepad_widgets::script_mod(vm);
            super::script_mod(vm);
            DsoPlot::script_new_with_default(vm)
        });
        plot.appearance.persistence = crate::persistence::Persistence::Infinite;
        let pass = DrawPass::new(&mut cx);
        let mut list = DrawList2d::new(&mut cx);
        let rect = rectangle(0., 0., 160., 80.);
        pass.set_size(&mut cx, rect.size);
        let event = DrawEvent::default();
        let mut draw = CxDraw::new(&mut cx, &event);
        let mut cx = Cx2d::new(&mut draw);
        cx.begin_pass(&pass, Some(1.0));
        list.begin_always(&mut cx);
        cx.begin_root_turtle(rect.size, Layout::flow_down());
        let origin = Instant::now();
        let mut data = PlotReadings {
            meters: Default::default(), meter_driver: None, meter_functions: [None; 4],
            phase_inputs: [[Channel::Ch1, Channel::Ch2]; 4], math: Default::default(), filters: Default::default(), frames: Default::default(),
            spectra: Default::default(), trends: Default::default(), presets: [Preset::Meter; 4], overlays: Default::default(),
            logic: None, horizontal: None, active: 1, multiple: false,
            overlays_visible: false, cursor: None, depth: 1., status: String::new(), trigger: None,
        };
        for mode in [RenderMode::Surface, RenderMode::Waterfall, RenderMode::Phosphor] {
            plot.clear_channel(1);
            let mut previous = None;
            for sequence in 1..=4 {
                let mut frame = test_waveform(u64::from(sequence >= 3));
                frame.sequence = sequence;
                frame.synthetic_warmup = sequence < 3;
                frame.timed_samples = (!frame.synthetic_warmup).then_some(true);
                frame.running = true;
                frame.offset_volts = 0.;
                frame.samples.fill(if frame.synthetic_warmup { 0. } else { 1. });
                frame.received_at = origin + crate::capture::WARMUP_INTERVAL * (sequence - 1) as u32;
                let view = crate::WaveformView::of(&frame, mode);
                assert_eq!(previous.as_ref() == Some(&view), sequence == 4);
                previous = Some(view);
                data.frames[1] = Some(Arc::new(frame));
                plot.draw_rect.begin_many_instances(&mut cx);
                plot.waves(&mut cx, rect, 1., 2, 1, mode, &data);
                plot.draw_rect.end_many_instances(&mut cx);
                assert!(plot.live_records[1].is_some());
                let records = sequence.min(3);
                if mode == RenderMode::Phosphor {
                    let elapsed = crate::capture::WARMUP_INTERVAL * (records - 1) as u32;
                    assert_eq!(plot.draw_phosphor.clock.z, 1. + elapsed.as_secs_f32());
                } else {
                    let history = plot.waterfall_history[1].as_ref().unwrap();
                    assert_eq!(history.len, 1 + records as usize);
                    assert!(history.stamps[history.slot(0)] > history.stamps[history.slot(1)]);
                    let stride = history.stored_rows.len() / history.stamps.len();
                    let y = |age| history.stored_rows[history.slot(age) * stride + 1];
                    assert_eq!(y(0), if sequence < 3 { 0.5 } else { 0.375 });
                    assert_eq!(y(1), 0.5);
                    if mode == RenderMode::Surface && !cfg!(target_os = "macos") { assert!(history.panel.is_some()); }
                }
            }
        }
        cx.end_pass_sized_turtle();
        list.end(&mut cx);
        cx.end_pass(&pass);
    }

    #[test]
    fn a_panel_that_shows_the_surface_colour_is_not_painted_again() {
        let mut cx = Cx::new(Box::new(|_, _| {}));
        cx.set_global(Instrument::default());
        let mut plot = cx.with_vm(|vm| {
            makepad_widgets::script_mod(vm);
            super::script_mod(vm);
            DsoPlot::script_new_with_default(vm)
        });
        let pass = DrawPass::new(&mut cx);
        let mut list = DrawList2d::new(&mut cx);
        let size = dvec2(400., 240.);
        pass.set_size(&mut cx, size);
        // The full layers of plain colour each view lays over the whole plot.
        let mut fills = |on_surface: bool, mode| {
            let mut frames: crate::record_history::Frames = Default::default();
            frames[1] = Some(Arc::new(test_waveform(7)));
            let state = cx.get_global::<Instrument>();
            state.snapshot = Some(Arc::new(crate::capture::Snapshot {
                setup: Default::default(), ethernet_ip: None, trigger: None, status: String::new(),
                frame: None, frames, active_channel: None, channel_enabled: Some([false, true, false, false]),
            }));
            state.set_channel_render_mode(Channel::Ch2, mode);
            plot.on_surface = on_surface;
            let event = DrawEvent::default();
            let mut draw = CxDraw::new(&mut cx, &event);
            let mut cx = Cx2d::new(&mut draw);
            cx.begin_pass(&pass, Some(1.0));
            list.begin_always(&mut cx);
            cx.begin_root_turtle(size, Layout::flow_down());
            let _ = plot.draw_walk(&mut cx, &mut Scope::empty(), Walk::fill());
            cx.end_pass_sized_turtle();
            list.end(&mut cx);
            cx.end_pass(&pass);
            let shader = plot.draw_rect.draw_vars.draw_shader_id.unwrap().index;
            let map = &cx.draw_shaders[shader].mapping;
            let (ext, slots) = (map.rect_size.unwrap(), map.instances.total_slots);
            let items = &cx.draw_lists[list.id()].draw_items;
            (0..items.len()).filter(|&i| items[i].draw_call().is_some_and(|call| call.draw_shader_id.index == shader))
                .filter_map(|i| items[i].instances.as_ref())
                .flat_map(|data| data.chunks_exact(slots).map(|q| dvec2(q[ext] as f64, q[ext + 1] as f64)).collect::<Vec<_>>())
                .filter(|quad| *quad == size).count()
        };
        for mode in RenderMode::ALL {
            assert_eq!((fills(false, mode), fills(true, mode)), (1, 0), "{}", mode.name());
        }
    }

    #[test]
    fn the_plot_shaders_compile_on_every_backend() {
        let mut cx = Cx::new(Box::new(|_, _| {}));
        cx.with_vm(|vm| {
            makepad_widgets::script_mod(vm);
            super::script_mod(vm);
            for backend in ["metal", "hlsl", "glsl", "wgsl"] {
                for (name, value) in [
                    ("stroke", script_eval!(vm, {mod.shader.test_compile_draw_source(mod.draw.DsoStroke, #(backend.to_string()), false)})),
                    ("phase", script_eval!(vm, {mod.shader.test_compile_draw_source(mod.draw.DsoPhaseStroke, #(backend.to_string()), false)})),
                    ("fading", script_eval!(vm, {mod.shader.test_compile_draw_source(mod.widgets.DsoPlot.draw_fading_stroke, #(backend.to_string()), false)})),
                    ("phosphor", script_eval!(vm, {mod.shader.test_compile_draw_source(mod.widgets.DsoPlot.draw_phosphor, #(backend.to_string()), false)})),
                    ("spectrum", script_eval!(vm, {mod.shader.test_compile_draw_source(mod.widgets.DsoPlot.draw_spectrum, #(backend.to_string()), false)})),
                    ("spectrogram", script_eval!(vm, {mod.shader.test_compile_draw_source(mod.widgets.DsoPlot.draw_spectrogram, #(backend.to_string()), false)})),
                ] {
                    let text = vm.heap().string_with(value, |_heap, text| text.to_string()).expect("the compiler answers with source");
                    assert!(!text.starts_with("ERRORS"), "the {name} on {backend}: {text}");
                }
            }
        });
    }

    #[test]
    fn the_spectrogram_ramp_runs_smoothly_through_the_theme() {
        for theme in crate::display_appearance::Theme::ALL {
            let stops = theme.spectrum_ramp();
            let texels = ramp_texels(stops);
            let channels = |texel: u32| [16, 8, 0].map(|at| (texel >> at & 255) as i32);
            let stop = |c: Vec4f| [c.x, c.y, c.z].map(|v| (v * 255.).round() as i32);
            assert_eq!((channels(texels[0]), channels(texels[RAMP_TEXELS - 1])), (stop(stops[0]), stop(stops[4])));
            assert!(texels.windows(2).all(|w| channels(w[0]).iter().zip(channels(w[1])).all(|(a, b)| (a - b).abs() <= 1)), "{theme:?}");
        }
    }

    #[test]
    fn swiped_away_views_keep_their_history_textures() {
        let mut cx = Cx::new(Box::new(|_, _| {}));
        cx.set_global(Instrument::default());
        let mut plot = cx.with_vm(|vm| {
            makepad_widgets::script_mod(vm);
            super::script_mod(vm);
            DsoPlot::script_new_with_default(vm)
        });
        let pass = DrawPass::new(&mut cx);
        let mut list = DrawList2d::new(&mut cx);
        let size = dvec2(400., 240.);
        pass.set_size(&mut cx, size);
        let mut draw_as = |cx: &mut Cx, mode| {
            // the same record each time, received now: plots skip frames older than 3 s
            let mut frames: crate::record_history::Frames = Default::default();
            frames[1] = Some(Arc::new(test_waveform(7)));
            let state = cx.get_global::<Instrument>();
            state.snapshot = Some(Arc::new(crate::capture::Snapshot {
                setup: Default::default(), ethernet_ip: None, trigger: None, status: String::new(),
                frame: None, frames, active_channel: None, channel_enabled: Some([false, true, false, false]),
            }));
            state.set_channel_render_mode(Channel::Ch2, mode);
            let event = DrawEvent::default();
            let mut draw = CxDraw::new(cx, &event);
            let mut cx = Cx2d::new(&mut draw);
            cx.begin_pass(&pass, Some(1.0));
            list.begin_always(&mut cx);
            cx.begin_root_turtle(size, Layout::flow_down());
            let _ = plot.draw_walk(&mut cx, &mut Scope::empty(), Walk::fill());
            cx.end_pass_sized_turtle();
            list.end(&mut cx);
            cx.end_pass(&pass);
            (plot.phosphor[1].is_some(), plot.waterfall_history[1].as_ref().map(|h| h.atlas.texture_id()))
        };
        assert!(draw_as(&mut cx, RenderMode::Phosphor).0);
        let (_, waterfall) = draw_as(&mut cx, RenderMode::Waterfall);
        assert!(waterfall.is_some());
        // Neither view draws in Trace; swiping back finds both as they were.
        assert_eq!(draw_as(&mut cx, RenderMode::Trace), (true, waterfall));
        assert_eq!(draw_as(&mut cx, RenderMode::Waterfall), (true, waterfall));
    }

    #[test]
    fn synthetic_warmup_frame_draws_flat_trace_and_displays_status_without_nan() {
        let mut warmup = test_waveform(0);
        warmup.synthetic_warmup = true;
        warmup.timed_samples = None;
        warmup.samples = vec![0.0; 1000];
        warmup.dc_volts = f64::NAN;
        warmup.mean_volts = f64::NAN;
        warmup.rms_volts = f64::NAN;
        warmup.min_volts = f64::NAN;
        warmup.max_volts = f64::NAN;
        warmup.x_increment = (warmup.seconds_per_div * 10.0) / 1000.0;
        warmup.x_origin = -5.0 * warmup.seconds_per_div + warmup.delay_seconds;

        let frames = [Some(Arc::new(warmup)), None, None, None];
        let warmup = frames[0].as_deref().unwrap();
        assert_eq!(plot_status_for_frames(&frames, None, "Initializing FPGA..."), "Initializing FPGA...");
        assert_eq!(plot_status_for_frames(&frames, None, "MakepadOS Direct FPGA"), "Initializing FPGA...");
        assert_eq!(readout_dc_or_status(warmup, "Initializing FPGA..."), "Initializing FPGA...");
        assert_eq!(readout_dc_or_status(warmup, ""), "DC —");
        assert!(uses_live_trace(RenderMode::Trace, false));
        assert!(!uses_live_trace(RenderMode::Phosphor, false));
        for mode in [RenderMode::Waterfall, RenderMode::Surface] {
            assert!(!uses_live_trace(mode, false));
            assert!(uses_live_trace(mode, true));
        }

        let rect = rectangle(0.0, 0.0, 500.0, 200.0);
        let cal = PlotCalibration::new(rect, 1.0, warmup, false);
        let mut cols = 0usize;
        trace_columns(rect, warmup, &cal, |_, top, bottom| {
            assert!(bottom > top);
            cols += 1;
        });
        assert!(cols > 0);

        // Even a zero-counter AC frame without valid readings is a real acquisition.
        let mut ac_real = test_waveform(0);
        ac_real.coupling = Coupling::AC;
        ac_real.dc_volts = f64::NAN;
        ac_real.timed_samples = None;
        ac_real.min_volts = f64::NAN;
        ac_real.max_volts = f64::NAN;
        assert!(!ac_real.synthetic_warmup);
        assert_eq!(readout_dc_or_status(&ac_real, "Initializing FPGA..."), "AC coupled");

        let mut real = test_waveform(1);
        real.dc_volts = f64::NAN;
        assert_eq!(readout_dc_or_status(&real, "Initializing FPGA..."), "DC —");
        real.dc_volts = 0.0;
        assert_eq!(plot_status_for_frames(&[Some(Arc::new(real)), None, None, None], None, "MakepadOS Direct FPGA"), "");
    }
}
