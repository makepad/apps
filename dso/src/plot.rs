//! Calibrated 10 × 8 graticule. One batched column retains the extrema of
//! every ADC sample landing in that physical pixel. Sparse records interpolate
//! their adjacent samples, without extending the trace beyond the acquisition.
use crate::WaveformRecord;
use crate::{capture::{Channel, Coupling, Frame, TriggerSource, TriggerStatus, TriggerSweep}, seconds, ChannelLayout, Instrument, Preset, RenderMode, SwipeSet, CHANNELS};
use makepad_widgets::{event::{DigitId, ScrollEvent, ScrollPhase}, *};
use crate::host::Instant;
use crate::pane_overlays::{member_preset, PaneOverlay};
use crate::readout::{fit, rewrite, words, Quantity, TextLines};
use std::{fmt::{self, Display}, sync::Arc};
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
use overlay_plot::{Legend, LogicLanes, SharedLogic};
pub(crate) use math_plot::{math_text, MathViews, MATH_OPS};
#[path = "meter_plot.rs"]
mod meter_plot;
use meter_plot::{Bins, MeterTrend};
#[path = "preview_plot.rs"]
mod preview_plot;
use preview_plot::Preview;
pub(crate) use preview_plot::DsoPreviewLayer;
#[path = "axis_navigation.rs"]
mod axis_navigation;
#[path = "surface_plot.rs"]
mod surface_plot;
pub(crate) use surface_plot::SpectrumView;
use surface_plot::{Camera, HistoryLayers, PanelSurface};
#[path = "cursor_plot.rs"]
mod cursor_plot;
pub(crate) use cursor_plot::Cursors;
use cursor_plot::{CursorDrag, CursorOverlay};
#[path = "desktop_plot.rs"]
mod desktop_plot;
use desktop_plot::{BenchDrag, BenchView};
#[path = "measurement_gizmos.rs"]
pub(crate) mod measurement_gizmos;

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
        // Core colour and the extra reach of the optical halo in points.
        beam: vec4(0.0)
        focus: varying(vec4f)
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
            // Pairs are one sample period apart. Slow turns receive more light.
            let dwell = 1.0 / (1.0 + 0.38 * self.stroke_length)
            let pad = self.brush.x + self.brush.y + self.beam.w
            let row = floor(self.geom.pos.y * 0.5)
            let col = self.geom.pos.y - row * 2.0
            self.pos = vec2(mix(-pad, self.stroke_length + pad, col), (row*2.0 - 1.0)*pad)
            self.place(self.rect_pos + s.xy*self.rect_size + tangent*self.pos.x + vec2(-tangent.y,tangent.x)*self.pos.y)
            let core = mix(self.ink.rgb, self.beam.rgb, 0.1 + 0.9 * dwell)
            self.focus = vec4(core, 1.0) * (self.ink.a * (0.72 + 0.28 * dwell))
        }
        pixel: fn() {
            if min(min(self.room.x, self.room.y), min(self.room.z, self.room.w)) < 0.0 { discard() }
            let ends = self.ends
            let edge = ends.w - length(vec2(max(max(ends.x, ends.y), 0.0), ends.z))
            let core = smoothstep(0.0, 1.0, edge)
            let halo = smoothstep(-0.5 * self.beam.w / self.brush.y, 0.65, edge)
            return self.focus * core + self.tone * (0.28 * halo * (1.0 - core))
        }
    }

    // One sweep's stamp in the retained exposure image.
    set_type_default() do #(DrawPhosphorSweep::script_shader(vm)){
        ..mod.draw.DrawQuad
        color_format: @Rf32
        pixel: fn() { return vec4(self.stamp, 0.0, 0.0, 1.0) }
    }

    set_type_default() do #(DrawPhosphor::script_shader(vm)){
        ..mod.draw.DrawQuad,
        ..HalfInk
        ink: #xffda85
        tail_ink: #xe383e8
        exposure: texture_2d(float)
        detail: texture_2d(float)
        // Most recent exposure and optical gain. Zero gain keeps dots discrete.
        beam: vec2(0.0)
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
        gain: varying(float)
        emission: fn(now: float, stamp: float) -> float {
            if stamp <= 0.0 { return 0.0 }
            if stamp == self.clock.z { return 1.0 }
            if self.decay.x < 0.0 { return 0.48 }
            let age = max(0.0, now - stamp)
            if age >= self.decay.y { return 0.0 }
            return exp2(-age / self.decay.x)
        }
        vertex: fn() {
            self.vertex_pos = self.clip_and_transform_vertex(self.rect_pos, self.rect_size)
            self.uv = self.uv_window.xy + self.pos * self.uv_window.zw
            self.now = self.clock.x + (1.0 - self.clock.w) * max(0.0, self.draw_pass.time - self.clock.y)
            self.gain = self.beam.y * self.emission(self.now, self.beam.x)
        }
        pixel: fn() {
            if self.grade.w > 0.0 { return self.widen(self.palette(f16(self.pos.x)), 1.0h) }
            let uv = self.uv
            let stamp = self.exposure.sample_nearest(uv).x
            var glow = 0.0
            if self.gain > 0.0 { glow = self.gain * self.detail.sample_lod(uv, 0.0).x }
            if stamp <= 0.0 && glow <= 0.0 { return vec4(0.0) }
            if self.grade.y > 0.0 && stamp != self.clock.z { return vec4(0.0) }
            var intensity = self.emission(self.now, stamp)
            if self.grade.x > 0.0 {
                // BGRA8 stores a true unsigned 32-bit hit counter. Each byte
                // is decoded before forming the approximate display ratio.
                let bytes = floor(self.detail.sample_nearest(uv) * 255.0 + 0.5)
                let count = dot(bytes, vec4(65536.0, 256.0, 1.0, 16777216.0))
                let color = self.palette(f16(clamp(count / self.grade.x, 0.0, 1.0)))
                let shade = mix(color, vec3h(1.0h), f16(max(0.0, self.grade.z - 1.0) * 0.55))
                if self.decay.x < 0.0 { intensity = 1.0 }
                let alpha = f16(min(1.0, self.grade.z) * intensity)
                return self.widen(shade * alpha, alpha)
            }
            let core = self.half3(self.ink.rgb)
            let tail = self.half3(self.tail_ink.rgb)
            let alpha = f16(self.ink.a * intensity)
            let halo = f16(self.ink.a * glow) * (1.0h - alpha)
            let color = mix(tail, core, f16(intensity * intensity))
            return self.widen(color * alpha + mix(core, tail, 0.58h) * halo, alpha + halo)
        }
    }

    // The front plane is the calibrated 2D plot. The camera shears the time
    // axis out of that plane. Depth is ordinal, even for coincident timestamps.
    set_type_default() do #(DrawWaterfall::script_shader(vm)){
        ..mod.draw.DrawQuad
        alpha_blend: false
        depth_write: true
        records: texture_2d(float)
        ink: #xffda85
        ground: uniform(#x191127)
        valley: uniform(#x28bfcf)
        slope: uniform(#xa479ff)
        crest: uniform(#xffbe60)
        camera: vec4(0.0)
        pair: vec4(0.0)
        format: vec4(0.0)
        domain: varying(vec3f)
        facet: varying(vec4f)
        tint: varying(vec3f)
        mvp: uniform(mat4x4f(
            1.0, 0.0, 0.0, 0.0,
            0.0, 1.0, 0.0, 0.0,
            0.0, 0.0, 1.0, 0.0,
            0.0, 0.0, 0.0, 1.0
        ))
        project: fn(at: vec2, z: float, lane: float, light: float, major: float) -> vec4 {
            let surface = self.format.x
            let height = 1.0 - at.y
            let elevation = height * (1.0 - lane * (1.0 - surface))
            let point = self.rect_pos + self.rect_size * vec2(at.x, 1.0 - elevation) + self.camera.xy * z
            let clipped = clamp(clamp(point, self.draw_clip.xy, self.draw_clip.zw) + self.draw_list.view_shift,
                self.draw_list.view_clip.xy, self.draw_list.view_clip.zw)
            let low = mix(self.valley.rgb, self.slope.rgb, smoothstep(0.12, 0.57, height))
            let high = mix(self.crest.rgb, self.ink.rgb, 0.32 * smoothstep(0.71, 1.0, height))
            self.tint = mix(low, high, smoothstep(0.49, 0.85, height))
            self.domain = vec3(at.x, elevation, z)
            // Measure skirt distance in screen points so the line follows
            // even steep edges. Surface edges use the interpolated strip lane.
            self.facet = vec4(mix((height - elevation) * self.rect_size.y, lane, surface), light, major, height)
            let depth = self.draw_depth + self.draw_call.zbias + (1.0 - z) * self.camera.z
            return self.mvp * vec4(clipped, depth, 1.0)
        }
        knot: fn(index: float, row: float) -> vec2 {
            let bin = floor(index * 0.5)
            let record = self.records.sample_nearest(vec2((bin + 0.5) * self.format.y, row), 0.0)
            return mix(record.xy, record.zw, index - 2.0 * bin)
        }
        vertex: fn() {
            let lane = self.geom.pos.y
            let edge = lane * self.format.x
            let row = mix(self.pair.x, self.pair.y, edge)
            let z = mix(self.pair.z, self.pair.w, edge)
            let x = self.geom.pos.x
            let left = floor(x)
            let right = step(0.5, fract(x))
            let a = self.knot(left, row)
            let b = self.knot(left + 1.0, row)
            var at = mix(a, b, right)
            // Collapse clipped intervals before rasterization. A transparent
            // fragment would still write depth and mask the next sweep.
            var valid = min(a.x, b.x)
            if self.format.x > 0.5 {
                let other = mix(self.pair.y, self.pair.x, edge)
                valid = min(valid, min(self.knot(left, other).x, self.knot(left + 1.0, other).x))
            }
            if valid < 0.0 { at = vec2(0.0) }
            self.vertex_pos = self.project(at, z, lane, -1.0, self.ink.a)
        }
        fragment: fn() { self.fb0 = self.pixel() }
        pixel: fn() {
            let z = self.domain.z
            let width = max(length(vec2(dFdx(self.facet.x), dFdy(self.facet.x))), 0.00001)
            let distance = self.facet.x / width
            let ridge = 1.0 - smoothstep(0.24, 1.25, distance / self.camera.w)
            let haze = 1.0 - smoothstep(0.0, 4.0, distance)
            let paper = step(0.5, self.ground.r)
            let foreground = 1.0 - smoothstep(0.0, 0.035, z)
            let wire = mix(self.tint, self.ink.rgb, 0.68 * foreground)
            var wash = 0.0
            if self.format.x > 0.5 {
                var light = self.facet.y
                if light < 0.0 {
                    let n = cross(dFdx(self.domain), dFdy(self.domain))
                    light = abs(dot(n, vec3(-0.43, 0.79, 0.44))) / max(length(n), 0.00000001)
                }
                let x = self.domain.x * 40.0
                let dx = max(0.0001, abs(dFdx(x)) + abs(dFdy(x)))
                let mesh = 1.0 - smoothstep(0.0, min(0.48, dx * 0.96), abs(fract(x + 0.5) - 0.5))
                wash = 0.23 + 0.34 * light + 0.10 * mesh + 0.14 * haze + 0.09 * self.domain.y
            } else {
                let fade = self.domain.y / max(0.0001, self.facet.w)
                wash = fade * (0.09 + 0.24 * self.domain.y) + 0.28 * haze
            }
            let fill = mix(self.ground.rgb, self.tint, wash * (1.0 - paper * 0.27))
            let line = mix(wire, vec3(1.0), (1.0 - paper) * (0.07 + 0.14 * self.facet.z))
            let color = mix(fill, line, ridge)
            return vec4(mix(color, self.ground.rgb, z * (0.30 + 0.12 * z)), 1.0)
        }
    }

    set_type_default() do #(DrawSpectrumTrace::script_shader(vm)){
        ..mod.draw.DrawQuad,
        ..HalfInk
        fft_mid: uniform(#xc250af)
        fft_high: uniform(#xffab75)
        fft_peak: uniform(#xfff6d2)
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
            // Linear in the amplitude axis so the panel's separate fill
            // and outline meshes meet at exactly the same intensity.
            let wash = (0.50 - 0.44 * uv.y) * (1.0 - 0.50 * self.tint.w)
            self.spot = vec3(uv.x, uv.y, wash)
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
            // only the background or fill. The glow fits inside the same AA band.
            if y < lo_y - 2.5 { return vec4(0.0) }
            if y > hi_y + 2.5 {
                let fill = f16((1.0 - self.style.x) * wash * self.opacity)
                return self.widen(mid * fill, fill)
            }
            let slope = (band.y - band.x) * px_per_db
            let gap = abs(y - line_y) / sqrt(1.0 + slope * slope)
            let extent = max(lo_y - y, y - hi_y)
            let distance = max(gap, extent)
            let core = 1.0 - smoothstep(0.48 + self.style.x * 0.5, 1.38 + self.style.x * 0.7, distance)
            let light = 1.0 - smoothstep(0.0, 2.5, distance)
            let line = core + 0.32 * light * (1.0 - core)
            // Subpixel maxima/minima within a column still get a stroke.
            let tip = min((ref_db - band.x) * px_per_db, (ref_db - band.y) * px_per_db)
            let foot = max((ref_db - band.x) * px_per_db, (ref_db - band.y) * px_per_db)
            let whisker = max(min(tip - y, y - lo_y), min(y - foot, hi_y - y))
            let stroke = f16(max(line, smoothstep(-0.55, 0.45, whisker)))
            let fill = f16((1.0 - self.style.x) * wash * smoothstep(-0.5, 1.0, y - line_y))
            let ramp = mix(self.half3(self.fft_high.rgb), self.half3(self.fft_peak.rgb), f16(1.0 - uv.y))
            let tint = mix(ramp, color, own)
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
        measured_level: fn(rank: float, u: float) -> float {
            if rank < -self.time_axis.w || rank >= self.ring.z { return 0.0 }
            // One extra stored row lets the oldest sweep leave the viewport
            // smoothly when the ring is full and a new one arrives.
            let row = fract((self.ring.y - max(rank, 0.0) + 0.5) / (self.ring.x + 1.0) + 1.0)
            return (self.history.sample_nearest(vec2(u, row)).x - self.levels.x) / self.levels.y
        }
        visible_level: fn() -> float {
            if self.ring.w > 0.5 && self.ring.w < 1.5 { return self.pos.x }
            let position = self.history_pos.y
            let edge = floor(position + 0.5)
            let from_edge = position - edge
            // Weight the visible fractions of adjacent rows before the single
            // palette lookup. Clip each first so empty rows cannot drag a
            // neighbouring peak below the visible range.
            if abs(from_edge) < self.scroll.w {
                let before = clamp(self.measured_level(edge - 1.0, self.history_pos.x), 0.0, 1.0)
                let after = clamp(self.measured_level(edge, self.history_pos.x), 0.0, 1.0)
                return mix(before, after, 0.5 + 0.5 * from_edge / self.scroll.w)
            }
            return self.measured_level(floor(position), self.history_pos.x)
        }
        pixel: fn() { return self.ramp.sample_nearest(vec2(self.visible_level(), 0.5)) }
    }

    mod.widgets.DsoPreviewLayer = set_type_default() do #(DsoPreviewLayer::register_widget(vm)){
        draw_image +: {
            image: texture_2d(float)
            pixel: fn() { return self.image.sample(self.pos) * self.color.a }
        }
    }
    // The displays of the sci-fi themes. Each has its own glass under one calibrated graticule of
    // ten by eight divisions, whose lines fall on the same pixels as the classic one's.
    set_type_default() do #(DrawPlotTheme::script_shader(vm)){
        ..mod.draw.DrawQuad
        // Whether the physical pixel `k` of `span` is the one of the nearest line of `count`
        // divisions. Lines round to whole pixels and the last stays inside, as the classic ones do.
        rule: fn(k: vec2, span: vec2, count: vec2) -> vec2 {
            let i = floor(k * count / span + vec2(0.5))
            let line = min(floor(span * i / count + vec2(0.5)), ceil(span - vec2(1.51)))
            return vec2(1.0) - step(vec2(0.5), abs(k - line))
        }
        // A smooth hairline, for curves and slopes.
        hair: fn(d: float) -> float { return clamp(1.15 - abs(d) * self.draw_pass.dpi_factor, 0.0, 1.0) }
        comb: fn(p: vec2, pitch: float) -> float {
            let span = vec2(1.0, 1.732051)
            let at = p / pitch
            let a = abs(fract(at / span) - vec2(0.5)) * span
            let b = abs(fract(at / span + vec2(0.5)) - vec2(0.5)) * span
            let q = if dot(a, a) < dot(b, b) { a } else { b }
            return smoothstep(0.445, 0.5, max(q.x, dot(q, vec2(0.5, 0.8660254))))
        }
        pixel: fn() {
            let size = self.rect_size
            let p = self.pos * size
            let v = p - size * 0.5
            let m = abs(v)
            let q = min(p, size - p)
            let e = min(q.x, q.y)
            let cell = size / vec2(10.0, 8.0)
            // Distances to the nearest lines of the divisions.
            let g = abs(fract(v / cell + vec2(0.5)) - vec2(0.5)) * cell
            let span = size * self.draw_pass.dpi_factor
            let k = floor(p * self.draw_pass.dpi_factor)
            let lines = self.rule(k, span, vec2(10.0, 8.0))
            let fifths = self.rule(k, span, vec2(50.0, 40.0))
            let centre = vec2(1.0) - step(vec2(0.5), abs(k - floor(span * 0.5 + vec2(0.5))))
            let grid = max(lines.x, lines.y)
            let node = max(g.x, g.y)
            // Fine marks would run together in the small previews.
            let fine = smoothstep(110.0, 260.0, size.y)
            // A thumbnail keeps the glass and the divisions alone, so that its label can be read.
            let room = smoothstep(60.0, 110.0, size.y)
            let dots = fifths.x * fifths.y * fine
            let bright = 2.0 * self.grid_strength
            let full = step(1.5, self.grid_mode) * bright
            // Up to the middle setting the lines fade in; past it their ink moves on from the surface.
            let shown = min(bright, 1.0)
            let ground = self.surface.rgb
            let grid_ink = clamp(ground + (self.grid.rgb - ground) * max(bright, 1.0), vec3(0.0), vec3(1.0))
            let axis_ink = clamp(ground + (self.axis.rgb - ground) * max(bright, 1.0), vec3(0.0), vec3(1.0))
            let ticks = max(fifths.x * step(m.y, 3.0), fifths.y * step(m.x, 3.0)) * fine
            let a = self.accent.rgb
            let b = self.aux.rgb
            // The glass, the weight of the divisions, and the theme's own marks on them.
            var c = self.surface.rgb
            var weight = 1.0
            var spark = a
            var marks = 0.0
            if self.style < 10.5 {
                if self.style < 5.5 {
                    if self.style < 2.5 {
                        if self.style < 1.5 {
                            // Enterprise: periwinkle glass, stippled fifths and a segmented rail at the left.
                            c = c + b * 0.040 * (1.0 - self.pos.y)
                            let hue = if self.pos.y < 0.34 { a } else if self.pos.y < 0.66 { b } else { vec3(0.91, 0.53, 0.83) }
                            let gap = min(abs(self.pos.y - 0.34), abs(self.pos.y - 0.66)) * size.y
                            c = mix(c, hue, step(p.x, 2.5) * step(1.5, gap) * 0.80 * room)
                            spark = b
                            marks = max(dots * 0.42, step(node, 1.5) * 0.75)
                        } else {
                            // Tactical: range rings with aiming notches over scanned glass.
                            let turn = length(v)
                            let ring = self.hair(min(abs(turn - cell.y), abs(turn - 2.0 * cell.y)))
                            c = c + b * (0.018 * step(0.75, fract(p.y * 0.25)) + 0.05 * smoothstep(0.55, 1.0, length(v / size) * 1.41))
                            spark = b
                            marks = max(max(ring * (0.30 + 0.45 * step(min(m.x, m.y), 9.0)), step(node, 4.5) * grid * 0.85), dots * 0.26)
                        }
                    } else if self.style < 3.5 {
                        // Holodeck: a photon lattice with bright crossings and a faint net behind it.
                        let turn = v / cell
                        let net = self.hair((fract(turn.x + turn.y + 0.5) - 0.5) * cell.y * 0.7071)
                        let near = min(g.x, g.y)
                        c = c + a * 0.02 * (1.0 - self.pos.y)
                        marks = 0.46 / (1.0 + node * node * 0.40) + 0.075 / (1.0 + near * near * 0.14) + net * 0.10 * fine
                    } else if self.style < 4.5 {
                        // Klingon: a mesh of disruptor chevrons, clawed at the crossings.
                        let tooth = (fract((v.x - m.y * 0.57735) / cell.x + 0.5) - 0.5) * cell.x * 0.8660254
                        let claw = step(node, 7.0) * self.hair((g.x - g.y * 0.57735) * 0.8660254)
                        c = c + b * 0.055 * smoothstep(0.30, 0.0, q.y / size.y)
                        spark = vec3(0.27, 0.94, 0.55)
                        marks = max(self.hair(tooth) * 0.12, claw * 0.60 * fine)
                        weight = 0.85
                    } else {
                        // Oblivion: survey crosses round a punctured sight.
                        let sight = min(34.0, size.y * 0.17)
                        let ring = self.hair(length(v) - sight) * step(6.0, min(m.x, m.y))
                        c = c + a * 0.035 * (1.0 - self.pos.y)
                        spark = b
                        marks = max(max(grid * step(node, 5.0) * 0.62, dots * 0.24), ring * 0.42)
                        weight = 0.72
                    }
                } else if self.style < 7.5 {
                    if self.style < 6.5 {
                        // Rocinante: polar ranges and bearings over the divisions.
                        let turn = length(v)
                        let ring = self.hair((fract(turn / cell.y + 0.5) - 0.5) * cell.y)
                        let low = min(m.x, m.y)
                        let high = max(m.x, m.y)
                        let spoke = self.hair(min(0.7071 * (high - low), abs(0.92388 * low - 0.38268 * high)))
                        c = c + vec3(0.22, 0.84, 0.77) * 0.022
                        c = mix(c, b, step(q.x, 4.0) * step(g.y, 3.0) * 0.70 * room)
                        spark = vec3(0.22, 0.84, 0.77)
                        marks = max(ring * 0.24, spoke * (0.09 + 0.22 * step(0.5, ring)))
                    } else {
                        // Tron: a mirrored horizon in perspective, with glowing crossings.
                        let depth = max(0.12, m.y / size.y * 2.0)
                        let floor_at = vec2(v.x / cell.x, 4.0) / depth
                        let far = abs(fract(floor_at + vec2(0.5)) - vec2(0.5)) * cell.x * depth
                        let plane = self.hair(min(far.x, far.y * depth))
                        c = c + b * plane * depth * depth * 0.14 * fine
                        let near = min(g.x, g.y)
                        marks = max(0.62 / (1.0 + node * node * 0.30), 0.16 / (1.0 + near * near))
                    }
                } else if self.style < 8.5 {
                    // Stark: split annuli round the origin and a gold tracking arc.
                    let turn = length(v)
                    let unit = min(size.x, size.y)
                    let split = step(6.0, min(min(m.x, m.y), abs(m.x - m.y) * 0.7071))
                    let bands = max(self.hair(turn - unit * 0.32), self.hair(turn - unit * 0.415))
                    let arc = self.hair(max(abs(turn - unit * 0.34) - 0.8, 0.0)) * step(unit * 0.20, m.x)
                    c = c + a * 0.055 * max(0.0, 1.0 - turn / (unit * 0.62))
                    c = mix(c, b, min(arc * split * 0.25 * full, 1.0) * room)
                    marks = max(bands * split * 0.36, dots * 0.28)
                    weight = 0.80
                } else if self.style < 9.5 {
                    // Nostromo: green phosphor behind scan lines.
                    c = (c + a * 0.055) * (1.0 - 0.85 * dot(v / size, v / size)) * (0.86 + 0.14 * step(0.33, fract(p.y / 3.0)))
                    marks = max(dots * 0.42, grid * 0.06)
                } else {
                    // Spinner: broken magenta lines and cyan crossings on a violet dusk.
                    let dash = step(0.48, fract((p.x + p.y) * 0.14))
                    c = (c + vec3(0.27, 0.22, 0.37) * (0.20 - 0.17 * self.pos.y)) * (0.92 + 0.08 * step(0.5, fract(p.y * 0.5)))
                    let cross = grid * step(node, 5.0)
                    spark = mix(b, vec3(0.39, 0.92, 1.0), step(0.5, cross))
                    marks = max(grid * dash * 0.24, cross * 0.70)
                }
            } else if self.style < 15.5 {
                if self.style < 12.5 {
                    let shade = 1.0 - 0.80 * dot(v / size, v / size)
                    if self.style < 11.5 {
                        // Nixie: the cathode mesh behind the glass, with ringed rivets at the crossings.
                        let glint = 1.0 - smoothstep(0.0, 0.05, abs(self.pos.y - 0.02 - v.x * v.x / (size.x * size.x) * 0.34))
                        let ring = self.hair(length(g) - 4.5)
                        c = (c + b * 0.050 * self.comb(p, 6.0) * fine + a * 0.045 * glint) * shade
                        marks = max(step(length(g), 1.8) * 0.80, ring * 0.36 * fine)
                    } else {
                        // Vault: amber phosphor that blooms along the divisions.
                        let bloom = 1.0 - smoothstep(0.0, 4.5, min(g.x, g.y))
                        c = (c + a * 0.050) * shade * (0.84 + 0.16 * step(0.25, fract(p.y * 0.25)))
                        marks = max(bloom * 0.13, dots * 0.22)
                    }
                } else if self.style < 13.5 {
                    // MAGI: honeycomb that closes in from the rim, and a diamond at the origin.
                    let fade = 1.0 - smoothstep(0.0, 0.30, min(q.x / size.x, q.y / size.y))
                    c = c + a * (0.012 + fade * (0.020 + 0.16 * self.comb(p, 26.0) * fine))
                    let band = step(q.y, 3.0) * step(q.x, size.x * 0.17) * step(0.5, fract((p.x + p.y) / 14.0))
                    c = mix(c, a, band * 0.62 * room)
                    spark = vec3(0.34, 1.0, 0.42)
                    marks = max(self.hair((m.x + m.y - 7.0) * 0.7071) * 0.80, step(node, 1.5) * 0.45)
                } else if self.style < 14.5 {
                    // Akira: raked speed lines at the edges and a vernier along the top and bottom.
                    let lean = p.x + 0.286745 * p.y
                    let speed = step(0.90, fract(lean / 17.0)) * (1.0 - smoothstep(0.0, 44.0, q.y))
                    let tooth = 3.0 + 4.0 * step(4.5, fract(p.x / 30.0) * 5.0 + 0.5)
                    c = c + b * speed * 0.26 * fine
                    c = mix(c, vec3(1.0, 0.82, 0.30), step(q.y, tooth) * step(0.80, fract(p.x / 6.0)) * 0.55 * fine)
                    spark = vec3(0.20, 0.91, 1.0)
                    marks = max(dots * 0.40, step(node, 1.5) * 0.60)
                } else {
                    // Cyberbrain: an optical circuit whose crossings carry light.
                    let run = min(max(abs(q.y - 9.0), q.x - 62.0), max(abs(q.x - 62.0), abs(q.y - 16.0) - 7.0))
                    let wire = min(run, max(abs(q.y - 23.0), abs(q.x - 90.0) - 28.0))
                    let pin = length(q - vec2(118.0, 23.0))
                    c = c + a * (0.018 + (0.30 * self.hair(wire) + 0.45 / (1.0 + 0.20 * pin * pin)) * fine)
                    spark = mix(a, b, step(node, 3.0))
                    marks = max(max(fifths.x, fifths.y) * 0.075 * fine, (1.0 - smoothstep(0.75, 2.2, length(g))) * 0.75)
                }
            } else if self.style < 17.5 {
                if self.style < 16.5 {
                    // Gundam: a pitch ladder, range rings and a pair of target chevrons.
                    let unit = min(size.x, size.y) * 0.21
                    let turn = length(v)
                    let arcs = max(self.hair(turn - unit), self.hair(turn - unit * 0.76)) * max(step(m.x, unit * 0.36), step(m.y, unit * 0.36))
                    let chevron = self.hair(max(abs(m.x - unit - 14.0 + m.y * 0.72) - 0.8, 0.0)) * step(m.y, 13.0)
                    let rung = self.rule(k, span, vec2(10.0, 16.0)).y
                    let ladder = rung * step(abs(m.x - unit * 0.94), mix(8.0, 17.0, step(g.y, 1.0))) * step(m.y, cell.y * 2.2)
                    c = c + a * 0.030 * (1.0 - self.pos.y)
                    spark = mix(a, b, step(0.01, max(chevron, ladder)))
                    marks = max(max(arcs * 0.52, chevron * 0.85), max(ladder * 0.46, dots * 0.16))
                    weight = 0.85
                } else {
                    // Aperture: a clinical white chamber, blue at its left wall and orange at its right.
                    let wall = if self.pos.x < 0.5 { vec3(0.0, 0.60, 1.0) } else { b }
                    c = mix(c, wall, step(e, 2.5) * step(0.45, fract((p.x + p.y) * 0.09)) * 0.80 * room)
                    spark = self.axis.rgb
                    marks = max(dots * 0.60, grid * step(node, 4.0) * 0.80)
                }
            } else if self.style < 18.5 {
                // Ornithopter: faceted crossings over a bronze ground, fluted at the corners.
                let facet = self.hair((g.x + g.y - 5.0) * 0.7071)
                let flute = step(q.x + q.y, 44.0) * self.hair((fract((q.x + q.y) / 6.0) - 0.5) * 4.24)
                c = mix(c, vec3(0.19, 0.14, 0.08), 0.42 * self.pos.y)
                c = mix(c, b, flute * 0.42 * fine)
                spark = b
                marks = max(facet * 0.62, dots * 0.22)
            } else if self.style < 19.5 {
                // Sonar: range rings, bearings and one still sweep over deep water.
                let turn = length(v)
                let ring = self.hair((fract(turn / cell.y + 0.5) - 0.5) * cell.y)
                let spoke = self.hair(min(abs(m.x * 0.5 - m.y * 0.8660254), abs(m.y * 0.5 - m.x * 0.8660254)))
                let across = v.x * 0.6 + v.y * 0.8
                let ahead = step(0.0, v.x * 0.8 - v.y * 0.6) * (1.0 - smoothstep(3.6 * cell.y, 4.0 * cell.y, turn))
                let sweep = ahead * step(across, 0.0) * (1.0 - smoothstep(0.0, 0.55 * turn + 1.0, -across))
                c = mix(c, vec3(0.055, 0.20, 0.24), 0.62 / (1.0 + dot(v, v) / (size.y * size.y * 0.17)))
                c = c + a * 0.045 * sweep
                marks = max(max(ring * 0.24, spoke * 0.11 * step(turn, 4.0 * cell.y)), ahead * self.hair(across) * 0.30)
                weight = 0.80
            } else {
                // Quantum: a hexagonal lattice through which the colours of a prism run.
                let at = self.pos.x * 0.8 + self.pos.y * 0.2
                let cool = mix(vec3(0.20, 0.94, 1.0), vec3(0.62, 0.39, 1.0), min(at * 2.0, 1.0))
                spark = mix(cool, vec3(1.0, 0.39, 0.72), max(at * 2.0 - 1.0, 0.0))
                c = c + vec3(0.075, 0.045, 0.14) * (1.0 - abs(self.pos.y * 2.0 - 1.0))
                marks = max(self.comb(v, 38.0) * 0.17 * fine, (1.0 - smoothstep(0.8, 2.4, length(g))) * 0.85)
            }
            c = mix(c, grid_ink, grid * weight * step(1.5, self.grid_mode) * shown)
            c = mix(c, spark, clamp(marks * full * room, 0.0, 1.0))
            c = mix(c, axis_ink, max(max(centre.x, centre.y), ticks) * step(0.5, self.grid_mode) * shown)
            return vec4(clamp(c, vec3(0.0), vec3(1.0)), 1.0)
        }
    }

    // A single batch of rules, rings and badges. Dash lengths are in logical pixels.
    set_type_default() do #(DrawGizmo::script_shader(vm)){
        ..mod.draw.DrawQuad
        ink: #xffffff radius: 0.0 dash: vec2(0.0)
        pixel: fn() {
            let at = self.pos * self.rect_size
            let sdf = Sdf2d.viewport_px(at, self.draw_pass.dpi_factor)
            sdf.box(0.0, 0.0, self.rect_size.x, self.rect_size.y, self.radius)
            sdf.fill(self.ink)
            return sdf.result * (1.0 - step(0.58, fract(dot(at, self.dash))))
        }
    }

    mod.widgets.DsoPlot = set_type_default() do #(DsoPlot::register_widget(vm)){
        width: Fill height: Fill
        history_bins: 0
        draw_panel_surface +: {
            facets: vertex_buffer(mod.geom.IcoVertex, mod.geom.IcoGeom)
            vertex: fn() {
                let at = self.facets.pos
                let slot = self.facets.normal.w
                let rank = self.pair.x - slot
                let front = rank + self.pair.y * step(0.5, -rank)
                let dz = self.pair.z
                let z = (front + at.z) * dz
                let n = self.facets.normal.xyz * vec3(dz, dz, 1.0)
                let light = abs(dot(n, vec3(-0.43, 0.79, 0.44))) / max(length(n), 0.00000001)
                self.vertex_pos = self.project(at.xy, z, at.z, light, step(fract(slot * 0.25), 0.0))
            }
        }
        draw_fft_flyout +: {
            // Centre of the first physical row, relative to a sweep centre.
            atlas_pixel: uniform(vec3(0.0))
            vertex: fn() {
                let bin = self.geom.pos.x
                let lane = self.geom.pos.y
                let edge = lane * self.format.x
                let row = mix(self.pair.x, self.pair.y, edge)
                let column = bin * self.atlas_pixel.x
                let uv = vec2(fract(column) + 0.5 * self.atlas_pixel.x,
                    row + self.atlas_pixel.z + floor(column) * self.atlas_pixel.y)
                let db = self.records.sample_nearest(uv, 0.0).x
                let height = clamp((db - self.format.w) * self.format.z, 0.0, 1.0)
                let z = mix(self.pair.z, self.pair.w, edge)
                self.vertex_pos = self.project(vec2(bin * self.format.y, 1.0 - height), z, lane, -1.0, self.ink.a)
            }
        }
        draw_fft_panel +: {
            vertex: fn() {
                let address = abs(self.geom.pos.x) - 1.0
                let slot = floor(address / self.pair.w)
                let bin = address - slot * self.pair.w
                let edge = step(self.geom.pos.x, 0.0)
                let rank = self.pair.x - slot
                let z = (rank + self.pair.y * step(0.5, -rank) + edge) * self.pair.z
                let height = clamp((self.geom.pos.y - self.format.w) * self.format.z, 0.0, 1.0)
                self.vertex_pos = self.project(vec2(bin * self.format.y, 1.0 - height), z, edge, -1.0, 0.0)
            }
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
    #[live] beam: Vec4f,
}

#[derive(Script, ScriptHook)]
#[repr(C)]
pub struct DrawPhosphorSweep {
    #[deref] draw_super: DrawQuad,
    #[live] stamp: f32,
}

#[derive(Script, ScriptHook)]
#[repr(C)]
pub struct DrawPhosphor {
    #[deref] draw_super: DrawQuad,
    #[live] ink: Vec4f,
    #[live] tail_ink: Vec4f,
    #[live] beam: Vec2f,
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
    // Sweep displacement in points, depth span and ridge width in pixels.
    #[live] camera: Vec4f,
    // Near and far texture rows, then their normalized acquisition ranks.
    #[live] pair: Vec4f,
    // Surface flag, knot spacing, inverse dB range and dBV floor.
    #[live] format: Vec4f,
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
struct DrawGizmo {
    #[deref] draw_super: DrawQuad,
    #[live] ink: Vec4f,
    #[live] radius: f32,
    #[live] dash: Vec2f,
}

/// A sci-fi theme's display: its glass and the calibrated 10 × 8 graticule in one quad.
#[derive(Script, ScriptHook, Debug)]
#[repr(C)]
struct DrawPlotTheme {
    #[deref] draw_super: DrawQuad,
    // `Theme::shader_style`, from 1.
    #[live] style: f32,
    // 2 is the full graticule, 1 its centre lines, 0 none.
    #[live] grid_mode: f32,
    #[live] grid_strength: f32,
    #[live] surface: Vec4f,
    #[live] grid: Vec4f,
    #[live] axis: Vec4f,
    #[live] accent: Vec4f,
    #[live] aux: Vec4f,
}

#[derive(Script, ScriptHook, Widget)]
pub struct DsoPlot {
    #[uid] uid: WidgetUid,
    #[walk] walk: Walk,
    #[redraw] #[live] draw_rect: DrawColor,
    #[live] draw_plot_theme: DrawPlotTheme,
    #[live] draw_text: DrawText,
    #[live] draw_readout: DrawText,
    #[live] draw_gizmo: DrawGizmo,
    #[rust] gizmo_overlay: measurement_gizmos::Overlay,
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
    #[live] draw_phosphor_sweep: DrawPhosphorSweep,
    #[rust] phosphor: [Option<PhosphorHistory>; 4],
    #[rust] camera: Camera,
    #[rust] controls: surface_plot::HistoryControls,
    #[rust] stage_active: bool,
    #[rust] history_layers: HistoryLayers,
    #[live] draw_waterfall: DrawWaterfall,
    #[live] draw_panel_surface: DrawWaterfall,
    #[rust] waterfall_history: [Option<WaterfallHistory>; 4],
    #[live] draw_spectrum: DrawSpectrumTrace,
    #[live] draw_spectrogram: DrawSpectrogram,
    #[live] draw_fft_flyout: DrawWaterfall,
    #[live] draw_fft_panel: DrawWaterfall,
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
    #[rust] usb: crate::usb_strip::Picture,
    #[rust] swipe: Option<PaneSwipe>,
    #[rust] peer_swipe: Option<crate::screen_sync::Slide>,
    #[rust] cursor_drag: Option<CursorDrag>,
    /// The parts that only the desktop bench shows; none in the touch layout.
    #[rust] bench: Option<BenchView>,
    #[rust] bench_drag: Option<BenchDrag>,
    /// The setting a finished drag sent, and when: shown until the readback has it.
    #[rust] bench_sent: Option<(Instant, crate::Control)>,
    #[rust] navigation: axis_navigation::Navigation,
    #[rust] wave_zoom: bool,
    #[rust] history_record: Option<u64>,
    #[rust] live_records: [Option<TraceRecord>; 4],
    /// The texts of the last picture: their storage carries the next one's.
    #[rust] picture_text: PictureText,
    #[rust] line_text: String,
    #[rust] status_text: String,
    #[rust] meter_texts: [Option<(String, String)>; 4],
    #[rust] trend_bins: [Bins; 4],
    #[rust] peak_lines: TextLines,
}

#[derive(Default)]
struct PictureText {
    /// The name of the channel that is being drawn.
    label: String,
    names: Legend,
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

// Two independent endpoints per segment let the vertex shader collapse
// missing intervals without discard, including on the sides of clipped peaks.
fn history_geometry(cx: &mut Cx, detail: HistoryDetail) -> GeometryId {
    let keys = [id!(dso_stroke_64), id!(dso_stroke_128), id!(dso_stroke_256), id!(dso_stroke_512), id!(dso_stroke_1024)];
    let bins = detail as usize;
    let key = keys[(bins / 64).ilog2() as usize];
    cx.shared_geometry(key, |cx| {
        let elements = 2 * bins - 1;
        let mut vertices = Vec::with_capacity(elements * 8);
        let mut indices = Vec::with_capacity(elements * 6);
        for bin in 0..elements {
            for x in [bin as f32 + 0.125, bin as f32 + 0.875] {
                vertices.extend_from_slice(&[x, 0.0, x, 1.0]);
            }
        }
        for segment in 0..elements {
            let i = 4 * segment as u32;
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
        Self { panel: None, calibration, detail, stored_rows, atlas, origin, record: None,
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
        surface_plot::ring_slot(self.next, self.stamps.len(), age_order)
    }

    fn observe(&mut self, cx: &mut Cx, frame: &Frame) {
        let fresh = self.record != Some(frame.waveform_record());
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
        let i = frame.channel.index();
        let ink = self.waveform_colors(frame.channel).0;
        let projection = self.camera.project(plot, depth);
        let calibration = PlotCalibration::new(plot, pixel, frame, self.wave_zoom);
        let preview = self.preview_kind != 0;
        let desktop = cfg!(target_os = "macos") || (pixel < 0.8 && calibration.columns >= 1200);
        let ridge = if surface {
            (self.line_weight() * 0.65 / pixel).max(0.85) as f32
        } else {
            (self.line_weight() * 0.85 / pixel).max(1.25) as f32
        };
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
            let slots = history.stamps.len();
            let panel = !desktop && surface;
            let draw = if panel { &mut self.draw_panel_surface } else { &mut self.draw_waterfall };
            let list = self.history_layers.begin(cx, draw, projection, ink, ridge, self.detached_preview);
            draw.format = vec4f(if surface { 1.0 } else { 0.0 }, 1.0 / detail as usize as f32, 0.0, 0.0);
            if panel {
                draw.pair = vec4f(history.slot(0) as f32, slots as f32, 1.0 / (history.len - 1) as f32, 0.0);
                let panel = history.panel.get_or_insert_with(|| PanelSurface::new(cx, slots, detail as usize));
                draw.draw_vars.geometry_id = Some(panel.batch(cx, &history.stored_rows, history.next, history.len));
                draw.draw_abs(cx, projection.front);
            } else {
                draw.draw_vars.geometry_id = Some(history_geometry(cx, detail));
                draw.draw_vars.set_texture(0, &history.atlas);
                draw.strips(cx, projection.front, history.next, slots, history.len);
            }
            list.end(cx);
            self.draw_rect.begin_many_instances(cx);
        }
        if !overlay { self.live_trace(cx, projection.front, frame, pixel, ink); }
    }

}

// A mixed pane needs a single calibrated grid for every live trace, even
// when a secondary channel supplies the only history.
fn spatial_wave(group: u8, primary: usize, preset: Preset, presets: &[Preset; 4]) -> bool {
    preset.is_wave() && (0..4).any(|i| {
        let mode = if i == primary { preset } else { presets[i] };
        group & (1 << i) != 0 && matches!(mode, Preset::Wave(RenderMode::Surface | RenderMode::Waterfall))
    })
}

fn uses_live_trace(mode: RenderMode, overlay: bool) -> bool {
    mode == RenderMode::Trace
        || overlay && matches!(mode, RenderMode::Waterfall | RenderMode::Surface)
}

fn readout_dc_or_status<'a>(frame: &'a Frame, status: &'a str) -> impl Display + 'a {
    fmt::from_fn(move |f| {
        if frame.synthetic_warmup && !status.is_empty() { return words(status).fmt(f); }
        match frame.coupling {
            Coupling::AC => f.write_str("AC coupled"),
            Coupling::Ground => f.write_str("GND"),
            _ if frame.clipped => f.write_str("DC clipped"),
            _ => write!(f, "DC {}", Quantity::amount(frame.dc_volts, 4, frame.unit)),
        }
    })
}

fn plot_status_for_frames<'a>(frames: &[Option<Arc<Frame>>; 4], history_record: Option<u64>, state_status: &'a str) -> &'a str {
    if frames.iter().all(Option::is_none) {
        if history_record.is_some() {
            "Shared record unavailable on this display"
        } else {
            state_status
        }
    } else if history_record.is_none() && frames.iter().flatten().any(|f| f.synthetic_warmup) {
        crate::capture::WARMUP_STATUS
    } else {
        ""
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
        rewrite(&mut self.line_text, words(reason));
        self.draw_text.draw_abs(cx, plot.pos + dvec2(inset, y), fit(&mut self.line_text, max));
    }

    /// Where the readouts of a pane start, and the width they have.
    fn readout_line(plot: Rect, at_window_origin: bool) -> (Vec2d, f64) {
        let native_inset = if at_window_origin && cfg!(target_os = "macos") { 90.0 } else { 10.0 };
        let available = plot.size.x - native_inset - 80.0;
        if available < 270.0 { (dvec2(plot.pos.x + 10.0, plot.pos.y + 44.0), plot.size.x - 20.0) }
        else { (dvec2(plot.pos.x + native_inset, plot.pos.y + 9.0), available) }
    }

    fn annotations(&mut self, cx: &mut Cx2d, plot: Rect, plane: Rect, mode: RenderMode, frame: Option<&Frame>, no_data: &str, channel_label: &str, at_window_origin: bool, bottom: f64) {
        let mode_name = Preset::Wave(mode).label();
        let (start, available) = Self::readout_line(plot, at_window_origin);
        let mut text = std::mem::take(&mut self.line_text);
        let Some(f) = frame else {
            let status = if no_data.trim().is_empty() { "Awaiting waveform" } else { no_data };
            rewrite(&mut text, format_args!("{mode_name}   {}", words(status)));
            fit(&mut text, (available / 8.0).max(10.0) as usize);
            let width = Self::text_width(&self.draw_readout, cx, &text);
            self.annotation(cx, start, &text, width, true);
            self.line_text = text;
            return;
        };

        let run = match f.trigger_status {
            TriggerStatus::Stopped => "STOP",
            TriggerStatus::Waiting => "WAIT",
            _ => "RUN",
        };
        let time_div = displayed_time_div(f, self.wave_zoom);
        let normal = self.draw_readout.color;
        let mut drew_status = false;
        let mut x = start.x;
        for idx in 0..6 {
            match idx {
                0 => rewrite(&mut text, channel_label),
                1 => rewrite(&mut text, format_args!("{}/div", Quantity::amount(f.volts_per_div, 2, f.unit))),
                2 => rewrite(&mut text, format_args!("{}/div{}", Quantity::seconds(time_div, 2), if self.wave_zoom { " (4×)" } else { "" })),
                3 => rewrite(&mut text, mode_name),
                4 => rewrite(&mut text, readout_dc_or_status(f, no_data)),
                _ => rewrite(&mut text, run),
            };
            let width = Self::text_width(&self.draw_readout, cx, &text);
            x = self.gizmo_overlay.readout_x(x, start.y, width);
            if x + width > start.x + available { break; }
            self.draw_readout.color = if idx == 0 { self.channel_colors(f.channel).0 } else { normal };
            self.annotation(cx, dvec2(x, start.y), &text, width, true);
            if idx == 4 { drew_status = true; }
            x += width + 15.0;
        }
        self.draw_readout.color = normal;
        let fallback_y = if !drew_status && f.synthetic_warmup && !no_data.is_empty() && plot.size.y >= 42.0 {
            let max_w = (plot.size.x - 20.0).max(24.0);
            rewrite(&mut text, words(no_data));
            fit(&mut text, (max_w / 8.0).max(6.0) as usize);
            let width = Self::text_width(&self.draw_readout, cx, &text).min(max_w);
            let y = (start.y + 22.0).min(plot.pos.y + plot.size.y - 20.0);
            self.annotation(cx, dvec2(plot.pos.x + 10.0, y), &text, width, true);
            Some(y)
        } else {
            None
        };

        if !self.appearance.show_scale {
            self.line_text = text;
            return;
        }
        let bottom_y = plot.pos.y + plot.size.y - 18.0;
        let plot = plane;
        let voltage_ticks: &[i32] = if plot.size.y >= 430.0 { &[-3, -2, -1, 0, 1, 2, 3] }
            else if plot.size.y >= 76.0 { &[-2, 0, 2] } else { &[0] };
        for &div in voltage_ticks {
            let v = f.volts_per_div * f64::from(-div) - f.offset_volts;
            rewrite(&mut text, Quantity::amount(v, 3, f.unit));
            let width = Self::text_width(&self.draw_text, cx, &text);
            let y = plot.pos.y + plot.size.y * (0.5 + f64::from(div) / 8.0) - 15.0;
            let clear_fallback = fallback_y.is_none_or(|fy| y + 16.0 <= fy || y >= fy + 21.0);
            if clear_fallback && y + 15.0 <= bottom && (y > start.y + 21.0 || start.x - plot.pos.x > width + 12.0) {
                self.annotation(cx, dvec2(plot.pos.x + 7.0, y.max(plot.pos.y + 2.0)), &text, width, false);
            }
        }
        let time_ticks: &[i32] = if plot.size.x >= 780.0 { &[-5, -2, 0, 2, 5] }
            else if plot.size.x >= 220.0 { &[-5, 0, 5] } else if plot.size.x >= 160.0 { &[-5, 5] } else { &[0] };
        for &div in time_ticks {
            rewrite(&mut text, Quantity::seconds(f.delay_seconds + f64::from(div) * time_div, 3));
            let width = Self::text_width(&self.draw_text, cx, &text);
            let axis = plot.size.x * (0.5 + f64::from(div) / 10.0);
            let x = (axis - width * 0.5).clamp(7.0, (plot.size.x - width - 7.0).max(7.0));
            self.annotation(cx, dvec2(plot.pos.x + x, bottom_y), &text, width, false);
        }
        self.line_text = text;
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

/// The spectrogram transfer function as opaque BGRA texels.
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
        let uniforms = [id!(fft_mid), id!(fft_high), id!(fft_peak)];
        for (id, color) in uniforms.into_iter().zip(stops.into_iter().skip(2)) {
            self.draw_spectrum.draw_vars.set_uniform(cx, id, &[color.x, color.y, color.z, color.w]);
        }
        let colors = match theme {
            crate::display_appearance::Theme::Paper => [0x007983ff, 0x45478aff, 0xb43e18ff].map(Vec4f::from_u32),
            crate::display_appearance::Theme::Graphite => [0x28d9d4ff, 0xa183ffff, 0xffc054ff].map(Vec4f::from_u32),
            crate::display_appearance::Theme::Aperture => [0x0a7cc0ff, 0x4a5a9aff, 0xc4560cff].map(Vec4f::from_u32),
            _ => [stops[2], theme.palette().tail, stops[3]],
        };
        for draw in [&mut self.draw_waterfall, &mut self.draw_panel_surface, &mut self.draw_fft_flyout, &mut self.draw_fft_panel] {
            for (id, c) in [id!(ground), id!(valley), id!(slope), id!(crest)].into_iter().zip([stops[0], colors[0], colors[1], colors[2]]) {
                draw.draw_vars.set_uniform(cx, id, &[c.x, c.y, c.z, c.w]);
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
        let paper = self.applied_theme.is_some_and(|theme| theme.is_light());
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
        if self.paint_theme(cx, rect, crate::display_appearance::Grid::None) || self.on_surface { return; }
        self.draw_rect.color = self.surface_color;
        self.draw_rect.draw_abs(cx, rect);
    }

    fn grid(&mut self, cx: &mut Cx2d, plot: Rect, pixel: f64) {
        if self.paint_theme(cx, plot, self.appearance.grid) {
            // The callers go on in the batch of the lines.
            self.draw_rect.begin_many_instances(cx);
            return;
        }
        self.paint_surface(cx, plot);
        self.graticule(cx, plot, pixel);
    }

    /// A sci-fi theme's own display and graticule; false in a classic theme, which has none.
    fn paint_theme(&mut self, cx: &mut Cx2d, rect: Rect, grid: crate::display_appearance::Grid) -> bool {
        let Some(theme) = self.applied_theme.filter(|theme| theme.shader_style() > 0) else { return false };
        let draw = &mut self.draw_plot_theme;
        draw.style = f32::from(theme.shader_style());
        draw.grid_mode = match grid {
            crate::display_appearance::Grid::Full => 2.,
            crate::display_appearance::Grid::Half => 1.,
            crate::display_appearance::Grid::None => 0.,
        };
        draw.grid_strength = f32::from(self.appearance.grid_brightness) / 100.;
        draw.surface = self.surface_color;
        draw.grid = self.grid_color;
        draw.axis = self.axis_color;
        draw.accent = theme.control_colors().1;
        draw.aux = theme.aux_color();
        draw.draw_abs(cx, rect);
        true
    }

    /// Makes the themes' shader before one of them is chosen.
    pub(crate) fn prewarm_theme(&mut self, cx: &mut Cx) { self.draw_plot_theme.draw_vars.ensure_compiled(cx); }

    fn graticule(&mut self, cx: &mut Cx2d, plot: Rect, pixel: f64) {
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
    fn caption(&self) -> impl Display + '_ {
        let set = &self.context.sets[self.index];
        let view = if self.fraction.abs() < 0.5 { self.context.presets[self.index] } else { self.neighbor() };
        fmt::from_fn(move |f| {
            match set.position(view) { Some(at) => write!(f, "{}", at + 1)?, None => f.write_str("–")? }
            write!(f, "/{}   {}", set.views().len(), view.label())
        })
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
    filters: [Option<crate::conditioning::Badge>; 4],
    frames: [Option<Arc<Frame>>; 4],
    /// The same records where a drag has them (`DsoPlot::dragged`), for what draws a time axis.
    /// The spectra belong to `frames`.
    waves: [Option<Arc<Frame>>; 4],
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
    /// Keeps the storage of the texts and trends that were drawn for the next picture's.
    fn keep_texts(&mut self, data: PlotReadings) {
        self.status_text = data.status;
        for (kept, text) in self.meter_texts.iter_mut().zip(data.meters) {
            if let Some(text) = text { *kept = Some(text); }
        }
        for (kept, trend) in self.trend_bins.iter_mut().zip(data.trends) {
            if let Some(trend) = trend { *kept = trend.bins; }
        }
    }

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

    pub(crate) fn set_stage_active(&mut self, active: bool) {
        self.stage_active = active;
    }

    pub fn start_swipe(&mut self, cx: &mut Cx, pos: Vec2d, digit: Option<DigitId>) {
        if self.swipe.is_some() || self.cursor_drag.is_some() || self.bench_drag.is_some() || self.controls.is_dragging() { return; }
        if digit.is_some_and(|id| self.press_rotate(cx, pos, id)) { return; }
        if digit.is_some_and(|id| self.press_gizmo(cx, pos, id, true)) { return; }
        let Some(&(pane, group, first)) = self.panes.iter().flatten().find(|(rect, _, _)| rect.contains(pos)) else { return; };
        let viewport = self.area.rect(cx);
        let state = cx.get_global::<Instrument>();
        let context = SwipeContext::new(state);
        let index = (0..4).find(|&i| group & (1 << i) != 0 && self.channel_targets[i].is_some_and(|t| t.hit(pos, state.overlays_visible))).unwrap_or(first);
        if !context.enabled[index] { return; }
        if context.presets[first] != Preset::Wave(RenderMode::Multimeter) && first == index && index == state.selected_channel().index() {
            if let Some(digit) = digit {
                let plane = if spatial_wave(group, first, context.presets[first], &context.presets) {
                    self.camera.project(pane, state.waterfall_depth).front
                } else { pane };
                if self.start_cursor_drag(state, plane, viewport, pos, digit) { return; }
            }
        }
        if digit.is_some_and(|id| self.press_gizmo(cx, pos, id, false)) { return; }
        self.clear_peer_swipe(cx);
        self.swipe = Some(PaneSwipe { context, viewport, pane, index, digit,
            start: pos, pos, fraction: 0.0, speed: 0.0, last_motion: Instant::now(), phase: SwipePhase::Pending });
    }

    pub fn move_swipe(&mut self, cx: &mut Cx, pos: Vec2d, digit: Option<DigitId>) {
        if let Some(id) = digit {
            if self.move_rotate(cx, pos, id) { return; }
            if self.bench_drag.is_some() { return self.bench_move(cx, pos, id); }
            if self.move_gizmo(cx, pos, id) { return; }
        }
        if self.move_cursor_drag(cx, pos, digit) { return; }
        if let Some(s) = self.swipe.as_mut().filter(|s| s.digit == digit) {
            if s.move_to(pos) { cx.get_global::<Instrument>().focus_pane_channel(CHANNELS[s.index]); }
            if matches!(s.phase, SwipePhase::Dragging) { self.area.redraw(cx); }
        }
    }

    pub fn finish_swipe(&mut self, cx: &mut Cx, pos: Vec2d, digit: Option<DigitId>, cancelled: bool, tap: bool) -> bool {
        if let Some(id) = digit {
            if self.release_rotate(cx, pos, id, 0, cancelled) { return true; }
            if self.bench_drag.is_some() { self.bench_release(cx, pos, id, cancelled); return true; }
            if self.release_gizmo(cx, pos, id, cancelled) { return true; }
        }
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
                if let Some(seq) = crate::usb_strip::hit(&self.usb.targets, gesture.start) {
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
        self.controls.cancel();
        self.cursor_drag = None;
        self.gizmo_overlay.cancel();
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

    fn waves(&mut self, cx: &mut Cx2d, plot: Rect, plane: Rect, pixel: f64, group: u8, primary: usize, mode: RenderMode, data: &PlotReadings) {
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
            if let Some(f) = data.waves[i].as_deref() {
                let mode = modes[i];
                if matches!(mode, RenderMode::Waterfall | RenderMode::Surface) {
                    self.draw_history(cx, plot, f, pixel, data.depth, mode == RenderMode::Surface, overlay);
                } else if mode == RenderMode::Phosphor || sampled && mode == RenderMode::Trace {
                    let duration = self.appearance.duration(mode);
                    fronts[i] = self.phosphor_layer(cx, plane, f, pixel, duration);
                }
            }
        }
        for i in (0..4).filter(|&i| i != primary).chain(std::iter::once(primary)).filter(|&i| group & (1 << i) != 0) {
            let Some(f) = data.waves[i].as_deref() else { continue; };
            let ink = self.waveform_colors(CHANNELS[i]).0;
            let mode = modes[i];
            if uses_live_trace(mode, overlay) {
                self.live_trace(cx, plane, f, pixel, ink);
            } else if mode == RenderMode::Phosphor {
                self.draw_front(cx, plane, f, pixel, ink, fronts[i]);
            }
            if data.overlays_visible {
                self.markers(cx, plane, pixel, f, data.trigger);
            }
        }
    }

    fn picture(&mut self, cx: &mut Cx2d, plot: Rect, pixel: f64, group: u8, primary: usize, preset: Preset, at_origin: bool, data: &PlotReadings) {
        let mut text = std::mem::take(&mut self.picture_text);
        text.names.clear();
        self.picture_with(cx, plot, pixel, group, primary, preset, at_origin, data, &mut text);
        self.picture_text = text;
    }

    fn picture_with(&mut self, cx: &mut Cx2d, plot: Rect, pixel: f64, group: u8, primary: usize, preset: Preset, at_origin: bool, data: &PlotReadings,
        PictureText { label: label_text, names }: &mut PictureText) {
        let frame = data.waves[primary].as_deref();
        let record = self.history_record;
        let label = |i: usize| fmt::from_fn(move |f| {
            write!(f, "CH{}{}", CHANNELS[i].number(), if data.multiple && i == data.active { " active" } else { "" })?;
            if let Some(filter) = &data.filters[i] { write!(f, " {filter}")?; }
            if let Some(id) = record { write!(f, "  Record {id}")?; }
            Ok(())
        });
        let member_count = group.count_ones() as usize;
        if preset.shares_spectra() {
            // One grid carries every member's spectrum. The first with a result leads.
            let lead = std::iter::once(primary).chain((0..4).filter(|&i| group & (1 << i) != 0)).find(|&i| data.spectra[i].is_some()).unwrap_or(primary);
            let others = Self::shared_spectra(group, lead, data);
            let Preset::Wave(mode) = preset else { unreachable!() };
            self.spectrum_plot(cx, plot, pixel, mode, data.depth, data.frames[lead].as_deref(), data.spectra[lead].as_deref(), &data.status,
                CHANNELS[lead], rewrite(label_text, label(lead)), at_origin, data.overlays_visible, others);
            if member_count > 1 && data.overlays_visible {
                for i in (0..4).filter(|&i| i != lead && group & (1 << i) != 0) {
                    let ink = self.channel_colors(CHANNELS[i]).0;
                    match others[i].and_then(|(_, s)| s.peak_hz.zip(s.peak_dbv)) {
                        Some((f, db)) => names.push(format_args!("CH{}  {}  {db:.1} dBV", i + 1, Quantity::hertz(f, 4)), ink, Some(i)),
                        None => names.push(format_args!("CH{}  waiting", i + 1), ink, Some(i)),
                    }
                }
                self.legend(cx, plot, plot.pos.y + 32., 22., plot.pos.y + 30., names);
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
                        rewrite(label_text, label(i)), self.channel_colors(ch).0, !data.multiple, at_origin && row == 0, data.overlays_visible),
                    Preset::Wave(mode) => self.spectrum_plot(cx, band, pixel, mode, data.depth, data.frames[i].as_deref(),
                        data.spectra[i].as_deref(), &data.status, ch, rewrite(label_text, label(i)), at_origin && row == 0, data.overlays_visible, Default::default()),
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
        let projection = spatial_wave(group, primary, preset, &data.presets).then(|| self.camera.project(plot, data.depth));
        let plane = projection.map_or(plot, |p| p.front);
        if projection.is_some() {
            self.paint_surface(cx, plot);
            self.graticule(cx, plane, pixel);
        } else { self.grid(cx, plot, pixel); }
        self.waves(cx, plot, plane, pixel, group, primary, mode, data);
        self.draw_rect.end_many_instances(cx);
        let gizmo = projection.and_then(|_| self.rotate_gizmo(cx, plot, Self::readout_line(plot, at_origin).0.y + 31., pixel));
        if let Some(p) = projection.filter(|_| data.overlays_visible && self.appearance.show_scale) {
            let count = (0..4).filter(|&i| group & (1 << i) != 0).filter_map(|i| {
                let mode = if i == primary { preset } else { data.presets[i] };
                matches!(mode, Preset::Wave(RenderMode::Surface | RenderMode::Waterfall))
                    .then(|| self.waterfall_history[i].as_ref().map_or(0, |h| h.len))
            }).max().unwrap_or(0);
            self.history_scale(cx, plot, p, count, pixel, gizmo);
        }
        for i in (0..4).filter(|&i| i != primary && group & (1 << i) != 0) {
            let ink = self.channel_colors(CHANNELS[i]).0;
            match &data.frames[i] {
                Some(f) => names.push(format_args!("CH{}  {}/div", i + 1, Quantity::amount(f.volts_per_div, 2, f.unit)), ink, Some(i)),
                None => names.push(format_args!("CH{}  waiting", i + 1), ink, Some(i)),
            }
        }
        let bottom = self.pane_overlays(cx, plot, plane, pixel, primary, data, names);
        if projection.is_none() && self.history_record.is_none() && self.swipe.is_none() && self.peer_swipe.is_none() {
            self.draw_gizmos(cx, plane, pixel, group, &data.waves);
        }
        if let Some(cursor) = data.cursor.filter(|o| o.channel.index() == primary) {
            self.draw_cursors(cx, plane, pixel, cursor, at_origin);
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
        if (self.appearance.color_grade || self.appearance.sample_dots) && matches!(mode, RenderMode::Trace | RenderMode::Phosphor) && frame.is_some_and(|f| !f.synthetic_warmup) {
            self.grade_legend(cx, plot, primary);
        }
        // A low pane has room for one row over its traces.
        let y = (bottom - 24.).min(plot.pos.y + plot.size.y - 42.);
        let top = (Self::readout_line(plot, at_origin).0.y + 21.).max(if plot.size.y < 260. { y } else { f64::MIN });
        let bottom = self.legend(cx, plot, y, -22., top, names).min(bottom);
        if frame.is_none() && data.status.is_empty() {
            rewrite(label_text, format_args!("{} awaiting waveform", label(primary)));
            self.annotations(cx, plot, plane, mode, None, label_text, "", at_origin, bottom);
        } else {
            self.annotations(cx, plot, plane, mode, frame, &data.status, rewrite(label_text, label(primary)), at_origin, bottom);
        }
    }


}

impl Widget for DsoPlot {
    fn handle_event(&mut self, cx: &mut Cx, event: &Event, _scope: &mut Scope) {
        self.history_event(cx, event);
    }

    fn draw_walk(&mut self, cx: &mut Cx2d, _scope: &mut Scope, walk: Walk) -> DrawStep {
        self.controls.clear();
        self.gizmo_overlay.clear();
        let rect = cx.walk_turtle_with_area(&mut self.area, walk);
        if let Some((appearance,theme))=cx.get_global_ref::<Instrument>().map(|s| (s.appearance,s.theme)) {self.appearance=appearance;self.apply_plot_theme(cx, theme);}
        if self.meter_history_only {
            if let Some(s) = cx.get_global_ref::<Instrument>() {
                if let Some(ch) = s.fixture.voltage_input {
                    self.trace_weight = s.trace_weight;
                    self.trace_overrides = s.trace_colors;
                    self.history_record = None;
                    let trend = MeterTrend::read(&s.meter_history[ch.index()], Instant::now(), &mut self.trend_bins[ch.index()]);
                    let color = self.channel_colors(ch).0;
                    let pixel = 1. / cx.current_dpi_factor().max(1.);
                    self.draw_rect.color = self.surface_color;
                    self.draw_rect.draw_abs(cx, rect);
                    self.meter_chart(cx, rect, pixel, trend.as_ref(), color);
                    if let Some(trend) = trend { self.trend_bins[ch.index()] = trend.bins; }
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
        self.panes = panes;
        // The bench measures the front plane. Touch swipes keep the entire pane.
        if bench.is_some() {
            for (hit, group, first) in self.panes.iter_mut().flatten() {
                if spatial_wave(*group, *first, context.presets[*first], &context.presets) {
                    *hit = self.camera.project(*hit, state.waterfall_depth).front;
                    if hit.size.y < 15. { hit.size.y = 0.; }
                }
            }
        }
        let now = Instant::now();
        let trends = std::array::from_fn(|i| {
            let (current, preview) = visible[i];
            if !enabled[i] || (current != Preset::Meter && preview != Preset::Meter) { return None; }
            let end = if self.history_record.is_some() { frames[i].as_ref()?.received_at } else { now };
            MeterTrend::read(&state.meter_history[i], end, &mut self.trend_bins[i])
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
        let mut status = std::mem::take(&mut self.status_text);
        rewrite(&mut status, plot_status_for_frames(&frames, self.history_record, state.status()));
        let meters = std::array::from_fn(|i| {
            let meter = Preset::Wave(RenderMode::Multimeter);
            (enabled[i] && (visible[i].0 == meter || visible[i].1 == meter))
                .then(|| {
                    let mut text = self.meter_texts[i].take().unwrap_or_default();
                    state.write_pane_meter(CHANNELS[i], state.meter_functions[i], &mut text);
                    text
                })
        });
        let overlays = CHANNELS.map(|ch| PaneOverlay::ALL.map(|kind| state.overlay_carrier(ch, kind)));
        let logic = CHANNELS.iter().any(|&ch| state.shown_overlay(ch, PaneOverlay::Logic)).then(|| state.capture.as_ref().map(|c| c.logic())).flatten();
        let data = PlotReadings { presets: context.presets, overlays, logic, horizontal: state.snapshot.as_ref().and_then(|s| s.setup.horizontal), meters, meter_driver: state.driving_meter_pane(), meter_functions: state.meter_functions, phase_inputs: state.phase_inputs, math: CHANNELS.map(|ch| { let math = state.math(ch); crate::math_channel::MathConfig { enabled: math.enabled && bench.is_none(), ..math } }), filters: CHANNELS.map(|ch| state.prefilter_badge(ch)), waves: self.dragged(&frames), frames, spectra, trends, active, multiple: enabled.iter().filter(|v| **v).count() > 1, status,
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
        self.usb.targets.clear();
        if count == 0 {
            cx.get_global::<Instrument>().graded_acquisitions = [0; 4];
            self.grid(cx, rect, pixel);
            self.draw_rect.end_many_instances(cx);
            if data.overlays_visible { self.annotations(cx, rect, rect, modes[active], None, &data.status, "", bench.is_none(), f64::INFINITY); }
            else { self.empty_notice(cx, rect, bench.is_none(), if data.status.is_empty() { "Waiting for waveform" } else { &data.status }); }
            self.keep_texts(data);
            return DrawStep::done();
        }
        // A sci-fi theme's panes each have a display of their own.
        if count > 1 && self.applied_theme.is_none_or(|theme| theme.shader_style() == 0) { self.paint_surface(cx, rect); }
        for (k, (plot, group, primary)) in panes.into_iter().flatten().enumerate() {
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
                let mut caption = std::mem::take(&mut self.line_text);
                rewrite(&mut caption, swipe.caption());
                let width = Self::text_width(&self.draw_readout, cx, &caption);
                let ink = self.channel_colors(CHANNELS[swipe.index]).0;
                let ink = std::mem::replace(&mut self.draw_readout.color, ink);
                self.annotation(cx, plot.pos + dvec2((plot.size.x - width) * 0.5, plot.size.y - 30.0), &caption, width, true);
                self.line_text = caption;
                self.draw_readout.color = ink;
            } else {
                let preset = context.presets[primary];
                // The bench's X–Y picture is the selected channel's; its math trace has a pane.
                let group = if bench.is_some() && preset == Preset::Wave(RenderMode::Phase) { 1 << primary } else { group };
                self.picture(cx, plot, pixel, group, primary, preset, at_origin, &data);
                if let Some(bench) = bench.filter(|_| preset.is_wave()) {
                    let plane = self.panes[k].unwrap().0;
                    if plane.size.y >= 15. {
                        self.draw_references(cx, plane, pixel, group, primary, &data.waves);
                        self.draw_trigger_tag(cx, bench, plane, pixel, group, &data.waves);
                    }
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
        self.keep_texts(data);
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
    fn mixed_wave_panes_keep_a_shared_front_plane_during_a_swipe() {
        let trace = Preset::Wave(RenderMode::Trace);
        let surface = Preset::Wave(RenderMode::Surface);
        let presets = [trace, surface, Preset::Meter, Preset::Wave(RenderMode::SpectrumFlyout)];
        assert!(spatial_wave(3, 0, trace, &presets));
        assert!(spatial_wave(3, 1, surface, &presets));
        assert!(!spatial_wave(3, 1, trace, &presets));
        assert!(!spatial_wave(3, 0, Preset::Meter, &presets));
        assert!(!spatial_wave(9, 0, trace, &presets));
    }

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
            seen.push(swipe.caption().to_string());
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
            phase_inputs: [[Channel::Ch1, Channel::Ch2]; 4], math: Default::default(), filters: Default::default(), frames: Default::default(), waves: Default::default(),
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
                data.waves[1] = Some(Arc::new(frame));
                plot.draw_rect.begin_many_instances(&mut cx);
                plot.waves(&mut cx, rect, rect, 1., 2, 1, mode, &data);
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
                    ("theme", script_eval!(vm, {mod.shader.test_compile_draw_source(mod.widgets.DsoPlot.draw_plot_theme, #(backend.to_string()), false)})),
                    ("gizmos", script_eval!(vm, {mod.shader.test_compile_draw_source(mod.widgets.DsoPlot.draw_gizmo, #(backend.to_string()), false)})),
                    ("history", script_eval!(vm, {mod.shader.test_compile_draw_source(mod.widgets.DsoPlot.draw_waterfall, #(backend.to_string()), false)})),
                    ("fft history", script_eval!(vm, {mod.shader.test_compile_draw_source(mod.widgets.DsoPlot.draw_fft_flyout, #(backend.to_string()), false)})),
                    ("fft ribbons", script_eval!(vm, {mod.shader.test_compile_draw_source(mod.widgets.DsoPlot.draw_fft_panel, #(backend.to_string()), false)})),
                    ("facets", script_eval!(vm, {mod.shader.test_compile_draw_source(mod.widgets.DsoPlot.draw_panel_surface, #(backend.to_string()), false)})),
                    ("stroke", script_eval!(vm, {mod.shader.test_compile_draw_source(mod.draw.DsoStroke, #(backend.to_string()), false)})),
                    ("phase", script_eval!(vm, {mod.shader.test_compile_draw_source(mod.draw.DsoPhaseStroke, #(backend.to_string()), false)})),
                    ("fading", script_eval!(vm, {mod.shader.test_compile_draw_source(mod.widgets.DsoPlot.draw_fading_stroke, #(backend.to_string()), false)})),
                    ("phosphor sweep", script_eval!(vm, {mod.shader.test_compile_draw_source(mod.widgets.DsoPlot.draw_phosphor_sweep, #(backend.to_string()), false)})),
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
        assert_eq!(readout_dc_or_status(warmup, "Initializing FPGA...").to_string(), "Initializing FPGA...");
        assert_eq!(readout_dc_or_status(warmup, "").to_string(), "DC —");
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
        assert_eq!(readout_dc_or_status(&ac_real, "Initializing FPGA...").to_string(), "AC coupled");

        let mut real = test_waveform(1);
        real.dc_volts = f64::NAN;
        assert_eq!(readout_dc_or_status(&real, "Initializing FPGA...").to_string(), "DC —");
        real.dc_volts = 0.0;
        assert_eq!(plot_status_for_frames(&[Some(Arc::new(real)), None, None, None], None, "MakepadOS Direct FPGA"), "");
    }
}
