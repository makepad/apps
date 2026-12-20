//! A graph lives in world coordinates. Moving the camera changes two uniforms.
//! Only the inspector and the debounced feature search need CPU evaluations.

use crate::lab_controls::Params;
use crate::lab_shader::apply_shader;
use crate::math_ir::{compile, BytecodeProgram, Vars};
use makepad_widgets::makepad_platform::thread::{Class, FrameJob};
use makepad_widgets::*;
use std::f64::consts::{PI, TAU};
use std::fmt::Write;
use std::sync::Arc;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Kind {
    Explicit,
    Parametric,
    Polar,
    Implicit,
    Below,
    Above,
}

impl Kind {
    fn path(self) -> bool {
        matches!(self, Self::Parametric | Self::Polar)
    }
}

fn equation(source: &str) -> Result<(Kind, BytecodeProgram), String> {
    let mut depth = 0;
    for (offset, ch) in source.char_indices() {
        match ch {
            '(' => depth += 1,
            ')' => depth -= 1,
            '?' if depth == 0 => break,
            '=' | '<' | '>' | '≤' | '≥' if depth == 0 => {
                let left = &source[..offset];
                let rest = &source[offset + ch.len_utf8()..];
                let right = rest.strip_prefix('=').unwrap_or(rest);
                let start = source.len() - right.len();
                if right.contains('?') && (ch != '=' || rest.starts_with('=') || left.ends_with('!')) { break; }
                let (kind, program) = match (left.trim(), ch) {
                    ("y" | "r", '=') => {
                        let code = compile(right).map_err(|mut err| {
                            err.span = err.span.start + start..err.span.end + start;
                            err.to_string()
                        })?;
                        (if left.trim() == "r" { Kind::Polar } else { Kind::Explicit }, code)
                    }
                    _ => {
                        let kind = match ch {
                            '<' | '≤' => Kind::Below,
                            '>' | '≥' => Kind::Above,
                            _ => Kind::Implicit,
                        };
                        let code = compile(&format!("({left})-({right})")).map_err(|mut err| {
                            let original = |i: usize| if i <= offset + 1 {
                                i.saturating_sub(1)
                            } else {
                                (start + i.saturating_sub(offset + 4)).min(source.len())
                            };
                            err.span = original(err.span.start)..original(err.span.end);
                            err.to_string()
                        })?;
                        (kind, code)
                    }
                };
                if program.channels != 1 {
                    return Err("Both sides of an equation must be scalar".into());
                }
                return Ok((kind, program));
            }
            _ => {}
        }
    }
    let program = compile(source).map_err(|e| e.to_string())?;
    match program.channels {
        1 => Ok((Kind::Explicit, program)),
        2 => Ok((Kind::Parametric, program)),
        _ => Err("Enter a function of x or a pair (x(t), y(t))".into()),
    }
}

pub fn parse_curve(source: &str) -> Result<BytecodeProgram, String> {
    equation(source).map(|(_, program)| program)
}

// Okabe–Ito hues followed by distinct secondary series colours.
const PALETTE: [u32; 16] = [
    0x0085c8, 0xd55e00, 0x009e73, 0xcc79a7, 0xe69f00, 0x56b4e9, 0x7854c8, 0xc43b4b,
    0x2a9d8f, 0x9c6d41, 0xe05a93, 0x4e68be, 0x7d9d35, 0x14829a, 0xad58b7, 0xfa7044,
];

#[derive(Clone)]
struct Curve {
    source: String,
    title: String,
    kind: Kind,
    program: Arc<BytecodeProgram>,
    visible: bool,
    swatch: usize,
    range: (f64, f64),
}

impl Curve {
    fn new(source: &str, swatch: usize) -> Result<Self, String> {
        let (kind, program) = equation(source)?;
        let mut chars = source.chars();
        let mut title: String = chars.by_ref().take(24).collect();
        if chars.next().is_some() { title.push('…'); }
        Ok(Self {
            source: source.to_owned(),
            title,
            kind,
            program: Arc::new(program),
            swatch,
            visible: true,
            range: (0.0, TAU),
        })
    }

    fn ink(&self) -> Vec4f {
        let rgb = PALETTE[self.swatch];
        vec4((rgb >> 16) as f32 / 255.0, ((rgb >> 8) & 255) as f32 / 255.0, (rgb & 255) as f32 / 255.0, 1.0)
    }

    fn value(&self, x: f64, y: f64, vars: Vars) -> f64 {
        self.program.eval(&Vars {
            x, y, u: x, v: y, r: x.hypot(y), theta: y.atan2(x), z_re: x, z_im: y, phase: vars.t, ..vars
        })[0]
    }

    fn sample(&self, q: f64, vars: Vars) -> Vec2d {
        let t = if self.kind == Kind::Polar { vars.t } else { q };
        let p = self.program.eval(&Vars { t, theta: q, u: q, x: q, phase: vars.t, ..vars });
        if self.kind == Kind::Polar {
            dvec2(q.cos(), q.sin()) * p[0]
        } else {
            dvec2(p[0], p[1])
        }
    }

    fn trace(&self, p: Vec2d, vars: Vars, scale: f64) -> Vec2d {
        match self.kind {
            Kind::Explicit => dvec2(p.x, self.value(p.x, 0.0, vars)),
            Kind::Polar | Kind::Parametric => {
                // Pick the closest branch before refining along its parameter.
                let (lo, hi) = self.range;
                let step = (hi - lo) / 96.0;
                let mut best = lo;
                let mut best_distance = f64::INFINITY;
                for i in 0..=96 {
                    let q = lo + step * i as f64;
                    let distance = (self.sample(q, vars) - p).length();
                    if distance < best_distance {
                        best_distance = distance;
                        best = q;
                    }
                }
                let mut radius = step;
                for _ in 0..15 {
                    radius *= 0.5;
                    for q in [best - radius, best + radius] {
                        if q < lo || q > hi { continue; }
                        let distance = (self.sample(q, vars) - p).length();
                        if distance < best_distance {
                            best_distance = distance;
                            best = q;
                        }
                    }
                }
                self.sample(best, vars)
            }
            _ => {
                // Newton projection along the implicit curve's normal.
                let mut q = p;
                let h = 0.01 / scale;
                for _ in 0..8 {
                    let v = self.value(q.x, q.y, vars);
                    let gx = (self.value(q.x + h, q.y, vars) - v) / h;
                    let gy = (self.value(q.x, q.y + h, vars) - v) / h;
                    let delta = v / (gx * gx + gy * gy);
                    q -= dvec2(gx, gy) * delta;
                    if delta.abs() * gx.hypot(gy) < h { return q; }
                }
                dvec2(f64::NAN, f64::NAN)
            }
        }
    }
}

fn derivative(f: &impl Fn(f64) -> f64, x: f64) -> f64 {
    let h = f64::EPSILON.cbrt() * x.abs().max(1.0);
    (f(x + h) - f(x - h)) / (2.0 * h)
}

fn curvature(f: &impl Fn(f64) -> f64, x: f64) -> f64 {
    let h = f64::EPSILON.sqrt().sqrt() * x.abs().max(1.0);
    (f(x + h) - 2.0 * f(x) + f(x - h)) / (h * h)
}

// Safeguarded Newton with Brent's inverse interpolation and bisection.
// Accept a small residual, never just a small interval
// (a sign change across a pole is not a root).
fn root(f: &impl Fn(f64) -> f64, mut lo: f64, mut hi: f64) -> Option<f64> {
    let (mut a, mut b) = (f(lo), f(hi));
    if !a.is_finite() || !b.is_finite() || (a == 0.0 && b == 0.0) { return None; }
    if a == 0.0 { return Some(lo); }
    if b == 0.0 { return Some(hi); }
    if a.signum() == b.signum() { return None; }
    let tolerance = 1e-10 * a.abs().max(b.abs()).min(1.0);
    let mut previous = None;
    for _ in 0..64 {
        let (x, y) = if a.abs() <= b.abs() { (lo, a) } else { (hi, b) };
        let mut next = x - y / derivative(f, x);
        if !(lo < next && next < hi && (next - x).abs() < (hi - lo) * 0.75) {
            next = match previous {
                Some((z, c)) if a != c && b != c => {
                    lo * b * c / ((a - b) * (a - c))
                        + hi * a * c / ((b - a) * (b - c))
                        + z * a * b / ((c - a) * (c - b))
                }
                _ => lo + (hi - lo) * a / (a - b),
            };
            if !(lo + (hi - lo) * 0.1 < next && next < hi - (hi - lo) * 0.1) {
                next = (lo + hi) * 0.5;
            }
        }
        let v = f(next);
        if !v.is_finite() { return None; }
        if v.abs() <= tolerance { return Some(next); }
        if v.signum() == a.signum() {
            previous = Some((lo, a));
            lo = next;
            a = v;
        } else {
            previous = Some((hi, b));
            hi = next;
            b = v;
        }
    }
    None
}

fn integral(f: &impl Fn(f64) -> f64, a: f64, b: f64) -> Option<f64> {
    fn refine(f: &impl Fn(f64) -> f64, a: f64, b: f64, y: [f64; 3], eps: f64, depth: u8) -> Option<f64> {
        let m = (a + b) * 0.5;
        let l = f((a + m) * 0.5);
        let r = f((m + b) * 0.5);
        let coarse = (b - a) * (y[0] + 4.0 * y[1] + y[2]) / 6.0;
        let fine = (b - a) * (y[0] + 4.0 * (l + r) + 2.0 * y[1] + y[2]) / 12.0;
        if !coarse.is_finite() || !fine.is_finite() { return None; }
        let correction = (fine - coarse) / 15.0;
        if correction.abs() <= eps { return Some(fine + correction); }
        if depth == 0 { return None; }
        Some(refine(f, a, m, [y[0], l, y[1]], eps * 0.5, depth - 1)?
            + refine(f, m, b, [y[1], r, y[2]], eps * 0.5, depth - 1)?)
    }
    let mut total = 0.0;
    // Several seed panels reduce aliasing for periodic functions.
    for i in 0..8 {
        let l = a + (b - a) * (i as f64 / 8.0);
        let r = a + (b - a) * ((i + 1) as f64 / 8.0);
        let values = [f(l), f((l + r) * 0.5), f(r)];
        total += refine(f, l, r, values, 1e-10, 16)?;
    }
    total.is_finite().then_some(total)
}

#[derive(Default, Clone, Copy, Debug)]
struct Camera {
    center: Vec2d,
    zoom: f64,
}

impl Camera {
    fn scale(self) -> f64 {
        64.0 * self.zoom.exp()
    }

    fn world(self, offset: Vec2d) -> Vec2d {
        self.center + dvec2(offset.x, -offset.y) / self.scale()
    }

    fn local(self, point: Vec2d, size: Vec2d) -> Vec2d {
        let q = (point - self.center) * self.scale();
        size * 0.5 + dvec2(q.x, -q.y)
    }

    fn magnify(&mut self, offset: Vec2d, factor: f64) {
        let anchor = self.world(offset);
        self.zoom = (self.zoom + factor.ln()).clamp(1e-6f64.ln(), 1e6f64.ln());
        self.center += anchor - self.world(offset);
    }

    fn grid(self, pi: bool) -> f64 {
        if pi {
            let ratio = 64.0 / (self.scale() * PI);
            return PI * 2.0f64.powf(ratio.log2().round());
        }
        let n = 64.0 / self.scale();
        let base = 10.0f64.powf(n.log10().floor());
        let factor = n / base;
        base * if factor < 1.5 { 1.0 } else if factor < 3.5 { 2.0 } else if factor < 7.5 { 5.0 } else { 10.0 }
    }
}

#[derive(Clone, Copy)]
struct Mark {
    curve: usize,
    point: Vec2d,
    name: &'static str,
}

#[derive(Default)]
struct Analysis {
    marks: Vec<Mark>,
    area: Option<f64>,
}

// Look for sign changes in small screen-space intervals. All of this runs
// after pan, zoom or animation settles, never in the pointer-move path.
fn analyze(curves: &[Curve], vars: Vars, camera: Camera, size: Vec2d, bounds: Option<(usize, f64, f64)>) -> Analysis {
    let mut out = Analysis::default();
    let left = camera.center.x - size.x * 0.5 / camera.scale();
    let count = (size.x / 5.0).ceil().max(1.0) as usize;
    let dx = size.x / camera.scale() / count as f64;
    let valid = |c: &Curve| c.kind == Kind::Explicit && c.visible;
    for (i, curve) in curves.iter().enumerate().filter(|(_, c)| valid(c)) {
        let f = |x| curve.value(x, 0.0, vars);
        if let Some((id, a, b)) = bounds {
            if id == i { out.area = integral(&f, a, b); }
        }
        let mut scan = |test: &dyn Fn(f64) -> f64, name| {
            let mut last = f64::NEG_INFINITY;
            let mut y0 = test(left);
            for j in 0..count {
                let x0 = left + j as f64 * dx;
                let x1 = x0 + dx;
                let y1 = test(x1);
                if (y0 == 0.0 || y1 == 0.0 || y0.is_sign_positive() != y1.is_sign_positive())
                    && !(y0 == 0.0 && y1 == 0.0)
                {
                    if let Some(x) = root(&test, x0, x1) {
                        let y = f(x);
                        if x - last > dx * 0.5 && (y - camera.center.y).abs() * camera.scale() <= size.y * 0.5 {
                            let mut label = name;
                            if name == "Extremum" {
                                let dl = test(x - dx * 0.125);
                                let dr = test(x + dx * 0.125);
                                if dl * dr >= 0.0 { y0 = y1; continue; }
                                label = if y.abs() < 1e-9 { "Root · extremum" } else if dl < 0.0 { "Minimum" } else { "Maximum" };
                            }
                            out.marks.push(Mark { point: dvec2(x, y), curve: i, name: label });
                            last = x;
                        }
                    }
                }
                y0 = y1;
            }
        };
        scan(&f, "Root");
        scan(&|x| derivative(&f, x), "Extremum");
        for other in curves[..i].iter().filter(|c| valid(c)) {
            scan(&|x| f(x) - other.value(x, 0.0, vars), "Intersection");
        }
    }
    out
}

#[derive(Script, ScriptHook)]
#[repr(C)]
struct DrawPlot2d {
    #[deref]
    draw_super: DrawQuad,
}

#[derive(Script, ScriptHook)]
#[repr(C)]
struct DrawCurveSeg {
    #[deref]
    draw_super: DrawQuad,
    #[live]
    ends: Vec4f,
    #[live]
    ink: Vec4f,
    #[live]
    radius: f32,
    #[live]
    series: f32,
}

script_mod! {
    use mod.prelude.widgets_internal.*
    use mod.widgets.*
    use mod.shader.*

    mod.widgets.DrawPlot2d = set_type_default() do #(DrawPlot2d::script_shader(vm)){
        ..mod.draw.DrawMathShader
        grid: uniform(vec4(1.0, 0.0, 0.0, 0.0))
        bounds: uniform(vec4(0.0, 0.0, -1.0, 0.0))
        paper: uniform(vec4(1.0, 1.0, 1.0, 1.0))
        ink: uniform(vec4(0.0, 0.0, 0.0, 1.0))

        grid_line: fn(p: vec2, spacing: float) -> float {
            let frac = abs(fract(p / spacing + vec2(0.5, 0.5)) - vec2(0.5, 0.5))
            var dist = min(frac.x, frac.y) * spacing
            if self.grid.y > 0.5 {
                let rad = length(p)
                let circle = abs(fract(rad / spacing + 0.5) - 0.5) * spacing
                let arc = abs(fract(atan2(p.y, p.x) * 1.909859 + 0.5) - 0.5)
                dist = min(circle, arc * rad * 0.523599)
            }
            return 1.0 - smoothstep(0.15, 1.0, dist * self.camera.z)
        }

        stroke: fn(p: vec2, base: vec3, col: vec3, residual: float, series: float, side: float) -> vec3 {
            let gradient = vec2(dFdx(residual), dFdy(residual)) * self.draw_pass.dpi_factor
            let dist = abs(residual) / max(length(gradient), 1.0e-20)
            var shaded = base
            if residual * side > 0.0 {
                shaded = mix(base, col, 0.16)
            }
            if self.bounds.z == series {
                if p.x >= self.bounds.x && p.x <= self.bounds.y {
                    if p.y * residual <= 0.0 {
                        shaded = mix(base, col, 0.25)
                    }
                }
            }
            if dist < 1.65 {
                return mix(shaded, col, 1.0 - smoothstep(0.35, 1.65, dist))
            }
            return shaded
        }

        eval_curves: fn(p: vec2, base: vec3) -> vec3 { return base }

        pixel: fn() {
            let delta = (self.pos - vec2(0.5, 0.5)) * self.rect_size
            let p = self.camera.xy + vec2(delta.x, -delta.y) / self.camera.z
            let minor = self.grid_line(p, self.grid.x * 0.25)
            let major = self.grid_line(p, self.grid.x)
            let axis = 1.0 - smoothstep(0.25, 1.25, min(abs(p.x), abs(p.y)) * self.camera.z)
            let lines = max(max(minor * 0.055, major * 0.14), axis * 0.42)
            let base = mix(self.paper.xyz, self.ink.xyz, lines)
            return vec4(self.eval_curves(p, base), 1.0)
        }
    }

    // One instance per parameter interval. Evaluate both endpoints on the GPU
    // and crop the covering quad to the panel before calculating its capsule.
    mod.widgets.DrawCurveSeg = set_type_default() do #(DrawCurveSeg::script_shader(vm)){
        ..mod.draw.DrawMathShader
        segment: varying(vec4f)
        extent: varying(vec2f)
        sample_path: fn(q: float, series: float) -> vec2 { return vec2(0.0, 0.0) }
        project: fn(q: float) -> vec2 {
            let p = self.sample_path(q, self.series) - self.camera.xy
            return self.rect_size * 0.5 + vec2(p.x, -p.y) * self.camera.z
        }
        vertex: fn() {
            var start = self.ends.xy
            var stop = self.ends.zw
            if self.series >= 0.0 {
                start = self.project(self.ends.x)
                stop = self.project(self.ends.y)
            }
            let pad = vec2(self.radius + 1.0, self.radius + 1.0)
            let lo = clamp(min(start, stop) - pad, vec2(0.0, 0.0), self.rect_size)
            let hi = clamp(max(start, stop) + pad, vec2(0.0, 0.0), self.rect_size)
            let extent = max(hi - lo, vec2(0.001, 0.001))
            self.segment = vec4(start - lo, stop - lo)
            self.extent = extent
            self.vertex_pos = self.clip_and_transform_vertex(self.rect_pos + lo, extent)
        }
        pixel: fn() {
            let dp = self.pos * self.extent - self.segment.xy
            let ab = self.segment.zw - self.segment.xy
            let q = clamp(dot(dp, ab) / max(dot(ab, ab), 0.00001), 0.0, 1.0)
            let dist = length(dp - ab * q)
            let alpha = self.ink.w * (1.0 - smoothstep(self.radius - 0.65, self.radius + 0.65, dist))
            return vec4(self.ink.xyz * alpha, alpha)
        }
    }

    mod.widgets.CalcPlotBase = #(CalcPlot::register_widget(vm))
    mod.widgets.CalcPlot = set_type_default() do mod.widgets.CalcPlotBase {
        width: Fill height: Fill flow: Down spacing: 4
        draw_plot: mod.widgets.DrawPlot2d{}
        draw_seg: mod.widgets.DrawCurveSeg{}
        draw_text +: {text_style: theme.font_regular{font_size: 10.0} color: theme.color_text}
        paper: theme.color_bg_container
        ink: theme.color_text
        error: theme.color_error

        curves := PortalList{
            width: Fill height: 40 flow: Right align: Align{y: 0.5}
            Item := View{
                width: Fit height: 38 flow: Right align: Align{y: 0.5} spacing: 4
                padding: Inset{right: 12}
                swatch := CalcLabLabel{text: "●" draw_text.text_style.font_size: 15}
                choose := CalcLabButton{}
                eye := CalcLabButton{}
            }
        }
        View{
            width: Fill height: 38 flow: Right align: Align{y: 0.5} spacing: 6
            formula := CalcLabInput{width: Fill}
            remove := CalcLabButton{text: "Remove"}
        }
        CalcLabRow{
            integrate := CalcLabButton{text: "∫ Area"}
            reset := CalcLabButton{text: "Reset"}
            unit := CalcLabButton{text: "1:1"}
            pi_grid := CalcLabButton{text: "π grid"}
            polar_grid := CalcLabButton{text: "Polar grid"}
            domain := View{
                width: Fit height: 38 flow: Right align: Align{y: 0.5} spacing: 4 visible: false
                variable := CalcLabLabel{text: "t"}
                lo := CalcLabInput{width: 74 text: "0"}
                CalcLabLabel{text: "to"}
                hi := CalcLabInput{width: 74 text: "tau"}
            }
            explicit := CalcLabButton{text: "+ y(x)"}
            pair := CalcLabButton{text: "+ Pair"}
            rose := CalcLabButton{text: "+ Polar"}
            implicit := CalcLabButton{text: "+ Implicit"}
            region := CalcLabButton{text: "+ Region"}
        }
        canvas := TurtleStep{width: Fill height: Fill clip_x: true clip_y: true}
        params := CalcLabParams{}
    }
}

// Formula source never enters Splash. Only the typed emitter's output does.
fn shaders(curves: &[Curve]) -> Result<(String, String), String> {
    let prelude = "use mod.std.*\nuse mod.pod.*\nuse mod.math.*\nuse mod.shader.*\n";
    let common = "
        let a = self.params.x
        let b = self.params.y
        let c = self.params.z
        let d = self.params.w
        let phase = self.camera.w
        let z = 0.0
        let f = 0.0
        let sr = 0.0
    ";
    let mut field = format!("{prelude}mod.widgets.DrawPlot2d{{
        eval_curves: fn(p: vec2, base: vec3) -> vec3 {{
        {common}
        let x = p.x
        let y = p.y
        let u = x
        let v = y
        let z_re = x
        let z_im = y
        let t = self.camera.w
        let r = length(p)
        let theta = atan2(y, x)
        var painted = base\n");
    let mut paths = format!("{prelude}mod.widgets.DrawCurveSeg{{
        sample_path: fn(q: float, series: float) -> vec2 {{
        {common}
        let x = q
        let y = 0.0
        let u = q
        let v = 0.0
        let z_re = 0.0
        let z_im = 0.0
        let r = 0.0
        let theta = q\n");
    for (i, curve) in curves.iter().enumerate().filter(|(_, c)| c.visible) {
        let expr = curve.program.shader().map_err(|e| e.to_string())?;
        if curve.kind.path() {
            let (time, point) = if curve.kind == Kind::Polar {
                ("self.camera.w", format!("vec2(cos(q), sin(q)) * ({expr})"))
            } else {
                ("q", expr)
            };
            writeln!(paths, "if series == {i}.0 {{\nlet t = {time}\nreturn {point}\n}}").unwrap();
        } else {
            let color = curve.ink();
            let side = match curve.kind {
                Kind::Below => "-1.0",
                Kind::Above => "1.0",
                _ => "0.0",
            };
            let residual = if curve.kind == Kind::Explicit { format!("y - ({expr})") } else { expr };
            writeln!(field, "painted = self.stroke(p, painted, vec3({:.6}, {:.6}, {:.6}), {residual}, {i}.0, {side})",
                color.x, color.y, color.z).unwrap();
        }
    }
    field.push_str("return painted\n}\n}\n");
    paths.push_str("return vec2(0.0, 0.0)\n}\n}\n");
    Ok((field, paths))
}

#[derive(Clone, Copy)]
enum Drag {
    Pan(Vec2d, Camera),
    Area(usize, f64),
}

#[derive(Script, ScriptHook, Widget)]
pub struct CalcPlot {
    #[deref]
    view: View,
    #[live]
    draw_plot: DrawPlot2d,
    #[live]
    draw_seg: DrawCurveSeg,
    #[live]
    draw_text: DrawText,
    #[live]
    paper: Vec4f,
    #[live]
    ink: Vec4f,
    #[live]
    error: Vec4f,
    #[rust]
    params: Params,
    #[rust]
    curves: Vec<Curve>,
    #[rust]
    compiled: (String, String),
    #[rust]
    selected: usize,
    #[rust]
    editor_timer: Timer,
    #[rust]
    message: String,
    #[rust]
    camera: Camera,
    #[rust]
    size: Vec2d,
    #[rust]
    pi: bool,
    #[rust]
    polar: bool,
    #[rust]
    integrating: bool,
    #[rust]
    bounds: Option<(usize, f64, f64)>,
    #[rust]
    drag: Option<Drag>,
    #[rust]
    pointer: Option<Vec2d>,
    #[rust]
    pinned: Option<Mark>,
    #[rust]
    analysis: Analysis,
    #[rust]
    settle: Timer,
    #[rust]
    job: Option<FrameJob<Analysis>>,
    #[rust]
    frame: NextFrame,
    #[rust]
    started: bool,
}

impl CalcPlot {
    pub fn pause(&mut self, cx: &mut Cx) {
        self.params.pause(cx, &self.view);
        if !self.editor_timer.is_empty() {
            cx.stop_timer(self.editor_timer);
            self.editor_timer = Timer::empty();
            if let Err(e) = self.edit(cx) { self.message = e; }
        }
        self.drag = None;
        self.pointer = None;
        if !self.settle.is_empty() { cx.stop_timer(self.settle); }
        self.settle = Timer::empty();
        self.job = None;
        self.size = Vec2d::default();
    }

    fn invalidate(&mut self, cx: &mut Cx) {
        self.pinned = None;
        self.job = None;
        self.analysis = Analysis::default();
        if !self.settle.is_empty() { cx.stop_timer(self.settle); }
        self.settle = if self.params.playing || self.drag.is_some() {
            Timer::empty()
        } else {
            cx.start_timeout(0.13)
        };
        self.view.redraw(cx);
    }

    fn search(&mut self, cx: &mut Cx, event: &Event) {
        if self.settle.is_event(event).is_some() {
            self.settle = Timer::empty();
            let (curves, vars, camera, size, bounds) =
                (self.curves.clone(), self.params.vars, self.camera, self.size, self.bounds);
            match cx.task_pool().submit_frame_job(Class::Visible, move || analyze(&curves, vars, camera, size, bounds)) {
                Ok(job) => {
                    self.job = Some(job);
                    self.frame = cx.new_next_frame();
                }
                Err(e) => {
                    self.message = e.to_string();
                    self.view.redraw(cx);
                }
            }
        }
        if self.frame.is_event(event).is_some() {
            if let Some(job) = &mut self.job {
                if let Some(result) = job.try_take() {
                    self.job = None;
                    match result {
                        Ok(data) => self.analysis = data,
                        Err(e) => self.message = e.to_string(),
                    }
                    self.view.redraw(cx);
                } else {
                    self.frame = cx.new_next_frame();
                }
            }
        }
    }

    fn apply_curves(&mut self, cx: &mut Cx, curves: Vec<Curve>) -> Result<(), String> {
        let sources = shaders(&curves)?;
        let paths_changed = sources.1 != self.compiled.1;
        if paths_changed {
            apply_shader(cx, &mut self.draw_seg.draw_super, &sources.1)?;
        }
        if sources.0 != self.compiled.0 {
            if let Err(e) = apply_shader(cx, &mut self.draw_plot.draw_super, &sources.0) {
                if paths_changed && !self.compiled.1.is_empty() {
                    apply_shader(cx, &mut self.draw_seg.draw_super, &self.compiled.1)?;
                }
                return Err(e);
            }
        }
        self.compiled = sources;
        self.curves = curves;
        self.message.clear();
        self.bounds = None;
        self.invalidate(cx);
        Ok(())
    }

    fn show_domain(&self, cx: &mut Cx) {
        let kind = self.curves.get(self.selected).map(|c| c.kind);
        self.widget(cx, ids!(domain)).set_visible(cx, kind.is_some_and(Kind::path));
        self.label(cx, ids!(variable)).set_text(cx, if kind == Some(Kind::Polar) { "θ" } else { "t" });
        self.widget(cx, ids!(remove)).set_visible(cx, !self.curves.is_empty());
    }

    fn select(&mut self, cx: &mut Cx, index: usize) {
        if !self.editor_timer.is_empty() { cx.stop_timer(self.editor_timer); }
        self.editor_timer = Timer::empty();
        self.selected = index.min(self.curves.len().saturating_sub(1));
        let current = self.curves.get(self.selected);
        let (lo, hi) = current.map_or((0.0, TAU), |c| c.range);
        self.text_input(cx, ids!(formula)).set_text(cx, current.map_or("", |c| &c.source));
        self.text_input(cx, ids!(lo)).set_text(cx, &lo.to_string());
        let upper = if hi == TAU { "tau".into() } else { hi.to_string() };
        self.text_input(cx, ids!(hi)).set_text(cx, &upper);
        self.show_domain(cx);
        self.message.clear();
        self.view.redraw(cx);
    }

    fn edit(&mut self, cx: &mut Cx) -> Result<(), String> {
        let formula = self.text_input(cx, ids!(formula)).text();
        let mut curves = self.curves.clone();
        let old = curves.get(self.selected);
        let mut curve = Curve::new(&formula, old.map_or(0, |c| c.swatch))?;
        if curve.kind.path() {
            let read = |s: &str| {
                let p = compile(s).map_err(|e| e.to_string())?;
                let x = p.eval(&self.params.vars)[0];
                if p.is_constant() && p.channels == 1 && (x as f32).is_finite() {
                    Ok(x)
                } else {
                    Err("Use finite numbers for the parameter interval".to_string())
                }
            };
            let lo = read(&self.text_input(cx, ids!(lo)).text())?;
            let hi = read(&self.text_input(cx, ids!(hi)).text())?;
            if lo >= hi { return Err("The interval must start below its end".into()); }
            curve.range = (lo, hi);
        }
        if old.is_some() {
            curves[self.selected] = curve;
        } else {
            curves.push(curve);
        }
        self.apply_curves(cx, curves)?;
        self.show_domain(cx);
        Ok(())
    }

    pub(crate) fn add_curve(&mut self, cx: &mut Cx, source: &str) -> Result<(), String> {
        let Some(swatch) = (0..PALETTE.len()).find(|id| self.curves.iter().all(|c| c.swatch != *id)) else {
            return Err("All 16 curves are in use. Remove one to add another.".into());
        };
        let mut curves = self.curves.clone();
        let index = curves.len();
        curves.push(Curve::new(source, swatch)?);
        self.apply_curves(cx, curves)?;
        self.select(cx, index);
        self.portal_list(cx, ids!(curves)).set_first_id_and_scroll(index, 0.0);
        self.started = true;
        Ok(())
    }

    fn actions(&mut self, cx: &mut Cx, actions: &Actions) -> Result<(), String> {
        let list = self.portal_list(cx, ids!(curves));
        for (i, item) in list.items_with_actions(actions) {
            if i >= self.curves.len() { continue; }
            if item.button(cx, ids!(choose)).clicked(actions) {
                self.select(cx, i);
                self.text_input(cx, ids!(formula)).set_key_focus(cx);
                return Ok(());
            }
            if item.button(cx, ids!(eye)).clicked(actions) {
                let mut curves = self.curves.clone();
                curves[i].visible = !curves[i].visible;
                return self.apply_curves(cx, curves);
            }
        }
        for id in [ids!(formula), ids!(lo), ids!(hi)] {
            let input = self.text_input(cx, id);
            if input.returned(actions).is_some() || input.changed(actions).is_some() {
                if !self.editor_timer.is_empty() { cx.stop_timer(self.editor_timer); }
                if input.returned(actions).is_some() {
                    self.editor_timer = Timer::empty();
                    return self.edit(cx);
                }
                self.editor_timer = cx.start_timeout(0.18);
                return Ok(());
            }
        }
        for (id, source) in [
            (ids!(explicit), "y = a*cos(b*x - t)"),
            (ids!(pair), "(3*cos(3*t), 2*sin(2*t))"),
            (ids!(rose), "r = 3*cos(5*theta + t)"),
            (ids!(implicit), "x^2 + y^2 = 4"),
            (ids!(region), "y <= x/2 + b"),
        ] {
            if !self.button(cx, id).clicked(actions) { continue; }
            self.add_curve(cx,source)?;
            self.text_input(cx, ids!(formula)).set_key_focus(cx);
            return Ok(());
        }
        if self.button(cx, ids!(remove)).clicked(actions) && !self.curves.is_empty() {
            let mut curves = self.curves.clone();
            curves.remove(self.selected);
            self.apply_curves(cx, curves)?;
            self.select(cx, self.selected);
            list.set_first_id_and_scroll(self.selected, 0.0);
        } else if self.button(cx, ids!(reset)).clicked(actions) {
            self.camera = Camera::default();
            self.bounds = None;
            self.invalidate(cx);
        } else if self.button(cx, ids!(unit)).clicked(actions) {
            self.camera.zoom = 0.0;
            self.invalidate(cx);
        } else if self.button(cx, ids!(pi_grid)).clicked(actions) {
            self.pi = !self.pi;
            self.button(cx, ids!(pi_grid)).set_text(cx, if self.pi { "Decimal" } else { "π grid" });
            self.view.redraw(cx);
        } else if self.button(cx, ids!(polar_grid)).clicked(actions) {
            self.polar = !self.polar;
            self.button(cx, ids!(polar_grid)).set_text(cx, if self.polar { "Cartesian" } else { "Polar grid" });
            self.view.redraw(cx);
        } else if self.button(cx, ids!(integrate)).clicked(actions) {
            self.integrating = !self.integrating;
            self.bounds = None;
            self.button(cx, ids!(integrate)).set_text(cx, if self.integrating { "Pan" } else { "∫ Area" });
            self.invalidate(cx);
        }
        Ok(())
    }

    fn snap(&self, at: Vec2d) -> Option<Mark> {
        let mut hit = None;
        let mut distance = 10.0 / self.camera.scale();
        for mark in &self.analysis.marks {
            let d = (mark.point - at).length();
            if d < distance {
                distance = d;
                hit = Some(*mark);
            }
        }
        hit
    }

    fn graph_event(&mut self, cx: &mut Cx, event: &Event) {
        let area = self.draw_plot.area();
        if !area.is_valid(cx) { return; }
        let rect = area.rect(cx);
        let origin = rect.pos + rect.size * 0.5;
        match event.hits(cx, area) {
            Hit::FingerScroll(e) => {
                self.camera.magnify(e.abs - origin, (-e.scroll.y * 0.004).exp());
                self.pointer = Some(e.abs - origin);
                self.invalidate(cx);
            }
            Hit::FingerPinch(e) => {
                self.camera.magnify(e.abs - origin, e.scale);
                self.invalidate(cx);
            }
            Hit::FingerHoverIn(e) | Hit::FingerHoverOver(e) => {
                cx.set_cursor(MouseCursor::Crosshair);
                self.pointer = Some(e.abs - origin);
                self.view.redraw(cx);
            }
            Hit::FingerHoverOut(_) => {
                self.pointer = None;
                self.view.redraw(cx);
            }
            Hit::FingerDown(e) => {
                let offset = e.abs - origin;
                self.pointer = Some(offset);
                let world = self.camera.world(offset);
                self.pinned = None;
                if self.integrating || e.modifiers.shift {
                    if self.curves.get(self.selected).is_some_and(|c| c.visible && c.kind == Kind::Explicit) {
                        self.drag = Some(Drag::Area(self.selected, world.x));
                        self.bounds = Some((self.selected, world.x, world.x));
                        self.invalidate(cx);
                    } else {
                        self.message = "Select a visible y(x) curve to measure its integral".into();
                    }
                } else if let Some(mark) = self.snap(world) {
                    self.pinned = Some(mark);
                } else {
                    self.drag = Some(Drag::Pan(e.abs, self.camera));
                }
                self.view.redraw(cx);
            }
            Hit::FingerMove(e) => {
                self.pointer = Some(e.abs - origin);
                match self.drag {
                    Some(Drag::Pan(start, camera)) => self.camera.center = camera.world(start - e.abs),
                    Some(Drag::Area(id, x)) => self.bounds = Some((id, x, self.camera.world(e.abs - origin).x)),
                    None => return,
                }
                self.invalidate(cx);
            }
            Hit::FingerUp(_) => {
                if self.drag.take().is_some() { self.invalidate(cx); }
            }
            _ => {}
        }
    }

    fn draw_list(&self, cx: &mut Cx2d, list: &mut PortalList) {
        list.set_item_range(cx, 0, self.curves.len());
        while let Some(i) = list.next_visible_item(cx) {
            let Some(curve) = self.curves.get(i) else { continue; };
            let item = list.item(cx, i, live_id!(Item));
            let swatch = item.label(cx, ids!(swatch));
            swatch.set_text_color(cx, curve.ink());
            swatch.set_text(cx, match (i == self.selected, curve.visible) {
                (true, true) => "✓ ●",
                (true, false) => "✓ ○",
                (false, true) => "●",
                (false, false) => "○",
            });
            item.button(cx, ids!(choose)).set_text(cx, &curve.title);
            item.button(cx, ids!(eye)).set_text(cx, if curve.visible { "Hide" } else { "Show" });
            item.draw_all(cx, &mut Scope::empty());
        }
    }

    fn trace(&self) -> Option<Mark> {
        if let Some(mark) = self.pinned { return Some(mark); }
        let world = self.camera.world(self.pointer?);
        if let Some(mark) = self.snap(world) { return Some(mark); }
        let mut best = None;
        let mut distance = f64::INFINITY;
        for (i, curve) in self.curves.iter().enumerate().filter(|(_, c)| c.visible) {
            let point = curve.trace(world, self.params.vars, self.camera.scale());
            let local = self.camera.local(point, self.size);
            if local.x < 0.0 || local.x > self.size.x || local.y < 0.0 || local.y > self.size.y { continue; }
            let d = (point - world).length();
            if d < distance {
                distance = d;
                best = Some(Mark { point, curve: i, name: "" });
            }
        }
        best
    }

    fn ticks(&mut self, cx: &mut Cx2d, rect: Rect, spacing: f64) {
        let scale = self.camera.scale();
        let zero = self.camera.local(Vec2d::default(), rect.size);
        let x_axis = (zero.y + 4.0).clamp(2.0, rect.size.y - 16.0);
        let y_axis = (zero.x + 5.0).clamp(3.0, rect.size.x - 56.0);
        self.draw_text.color = self.ink;
        self.draw_text.color.w = 0.76;
        self.draw_text.begin_many_instances(cx);
        for horizontal in [true, false] {
            let (origin, length, direction) = if horizontal { (zero.x, rect.size.x, 1.0) } else { (zero.y, rect.size.y, -1.0) };
            let step = spacing * scale;
            let first = (-origin / step).ceil();
            for n in 0..=(length / step).ceil() as usize {
                let index = first + n as f64;
                let axis = origin + index * step;
                if index == 0.0 || axis < 6.0 || axis > length - 10.0 { continue; }
                let value = direction * index * spacing;
                let label = if self.pi { format!("{}π", number(value / PI)) } else { number(value) };
                let at = if horizontal { dvec2(axis - 4.0, x_axis) } else { dvec2(y_axis, axis - 7.0) };
                self.draw_text.draw_abs(cx, rect.pos + at, &label);
            }
        }
        self.draw_text.end_many_instances(cx);
    }

    fn readout(&mut self, cx: &mut Cx2d, rect: Rect, pos: Vec2d, text: &str, color: Vec4f) {
        let laid = self.draw_text.layout(cx, 0.0, 0.0, None, false, Align::default(), text);
        let width = laid.size_in_lpxs.width as f64;
        let height = laid.size_in_lpxs.height as f64;
        let x = pos.x.clamp(12.0, (rect.size.x - width - 12.0).max(12.0));
        let y = pos.y.clamp(6.0, (rect.size.y - height - 6.0).max(6.0));
        let left = dvec2(x, y + height * 0.5);
        let mut paper = self.paper;
        paper.w = 0.94;
        self.draw_seg.line(cx, rect, left, left + dvec2(width, 0.0), paper, (height / 2.0 + 5.0) as f32);
        self.draw_text.color = color;
        self.draw_text.draw_abs(cx, rect.pos + dvec2(x, y), text);
    }

    fn draw_graph(&mut self, cx: &mut Cx2d, rect: Rect) {
        if rect.size.x < 60.0 || rect.size.y < 20.0 { return; }
        if self.size != rect.size {
            self.size = rect.size;
            self.invalidate(cx);
        }
        let vars = self.params.vars;
        let spacing = self.camera.grid(self.pi);
        let center = self.camera.center;
        let camera = [center.x as f32, center.y as f32, self.camera.scale() as f32, vars.t as f32];
        let params = [vars.a as f32, vars.b as f32, vars.c as f32, vars.d as f32];
        let bounds = self.bounds.map_or([0.0, 0.0, -1.0, 0.0], |(index, a, b)| {
            [a.min(b) as f32, a.max(b) as f32, index as f32, 0.0]
        });
        cx.push_clip_rect(rect);
        for draw in [&mut self.draw_plot.draw_super, &mut self.draw_seg.draw_super] {
            draw.set_uniform(cx, live_id!(camera), &camera);
            draw.set_uniform(cx, live_id!(params), &params);
        }
        let (paper, ink) = (self.paper, self.ink);
        self.draw_plot.set_uniform(cx, live_id!(paper), &[paper.x, paper.y, paper.z, paper.w]);
        self.draw_plot.set_uniform(cx, live_id!(ink), &[ink.x, ink.y, ink.z, ink.w]);
        self.draw_plot.set_uniform(cx, live_id!(grid), &[spacing as f32, self.polar as u8 as f32, 0.0, 0.0]);
        self.draw_plot.set_uniform(cx, live_id!(bounds), &bounds);
        self.draw_plot.draw_abs(cx, rect);

        let trace = self.trace();
        self.draw_seg.begin_many_instances(cx);
        for (i, curve) in self.curves.iter().enumerate().filter(|(_, c)| c.visible && c.kind.path()) {
            self.draw_seg.series = i as f32;
            self.draw_seg.radius = 1.0;
            self.draw_seg.ink = curve.ink();
            let (lo, hi) = curve.range;
            let count = rect.size.x.max(rect.size.y).ceil() as usize;
            let step = (hi - lo) / count as f64;
            for k in 0..count {
                let q = lo + k as f64 * step;
                self.draw_seg.ends = vec4(q as f32, (q + step) as f32, 0.0, 0.0);
                self.draw_seg.draw_abs(cx, rect);
            }
        }
        for mark in &self.analysis.marks {
            let at = self.camera.local(mark.point, rect.size);
            let ink = self.curves[mark.curve].ink();
            self.draw_seg.line(cx, rect, at, at, ink, 4.0);
            self.draw_seg.line(cx, rect, at, at, paper, 2.0);
        }
        let mut tooltip = None;
        if let Some(mark) = trace {
            let curve = &self.curves[mark.curve];
            let p = self.camera.local(mark.point, rect.size);
            let x = mark.point.x;
            let mut guides = curve.ink();
            guides.w = 0.5;
            self.draw_seg.line(cx, rect, dvec2(p.x, 0.0), dvec2(p.x, rect.size.y), guides, 0.5);
            self.draw_seg.line(cx, rect, dvec2(0.0, p.y), dvec2(rect.size.x, p.y), guides, 0.5);
            self.draw_seg.line(cx, rect, p, p, curve.ink(), 5.0);
            let xyz = format!("{} ({}, {})", mark.name, number(x), number(mark.point.y));
            let mut detail = None;
            if curve.kind == Kind::Explicit {
                let f = |x| curve.value(x, 0.0, vars);
                let m = derivative(&f, x);
                if m.is_finite() {
                    let d = dvec2(1.0, -m) * (72.0 / m.hypot(1.0));
                    self.draw_seg.line(cx, rect, p - d, p + d, guides, 1.0);
                }
                detail = Some(format!("f′  {}     f″  {}", number(m), number(curvature(&f, x))));
            }
            tooltip = Some((p, xyz, detail));
        }
        self.draw_seg.end_many_instances(cx);
        self.ticks(cx, rect, spacing);
        if let Some((p, xyz, detail)) = tooltip {
            let pos = dvec2(p.x + 18.0, if p.y < 68.0 { p.y + 18.0 } else { p.y - 58.0 });
            self.readout(cx, rect, pos, &xyz, ink);
            if let Some(detail) = detail {
                self.readout(cx, rect, pos + dvec2(0.0, 25.0), &detail, ink);
            }
        }
        let (note, color) = if !self.message.is_empty() {
            (self.message.clone(), self.error)
        } else if let Some((_, a, b)) = self.bounds {
            let value = match self.analysis.area {
                Some(x) => number(x),
                None if self.params.playing => "pause to compute".into(),
                None if self.drag.is_some() || !self.settle.is_empty() || self.job.is_some() => "…".into(),
                None => "undefined or did not converge".into(),
            };
            (format!("∫   {} → {}   =   {value}", number(a), number(b)), ink)
        } else if self.integrating {
            ("Drag across the graph to integrate the selected y(x)".into(), ink)
        } else if self.pointer.is_none() && self.pinned.is_none() {
            ("Drag to pan   ·   Scroll to zoom   ·   Shift-drag for ∫".into(), ink)
        } else { (String::new(), ink) };
        if !note.is_empty() { self.readout(cx, rect, dvec2(14.0, 12.0), &note, color); }
        cx.pop_clip_rect();
    }
}

fn number(value: f64) -> String {
    if !value.is_finite() { return "undefined".into(); }
    if value.abs() < 1e-12 { return "0".into(); }
    if !(0.0001..1e6).contains(&value.abs()) { return format!("{value:.3e}"); }
    format!("{value:.6}").trim_end_matches('0').trim_end_matches('.').into()
}

impl DrawCurveSeg {
    fn line(&mut self, cx: &mut Cx2d, rect: Rect, a: Vec2d, b: Vec2d, ink: Vec4f, radius: f32) {
        self.series = -1.0;
        self.ends = (a, b).into();
        self.ink = ink;
        self.radius = radius;
        self.draw_abs(cx, rect);
    }
}

impl Widget for CalcPlot {
    fn handle_event(&mut self, cx: &mut Cx, event: &Event, scope: &mut Scope) {
        self.view.handle_event(cx, event, scope);
        if !self.view.visible() || !self.started { return; }
        if self.params.handle(cx, &self.view, event) { self.invalidate(cx); }
        let result = if self.editor_timer.is_event(event).is_some() {
            self.editor_timer = Timer::empty();
            self.edit(cx)
        } else if let Event::Actions(actions) = event {
            self.actions(cx, actions)
        } else {
            Ok(())
        };
        if let Err(e) = result {
            self.message = e;
            self.view.redraw(cx);
        }
        self.graph_event(cx, event);
        self.search(cx, event);
    }

    fn draw_walk(&mut self, cx: &mut Cx2d, scope: &mut Scope, walk: Walk) -> DrawStep {
        if !self.started {
            self.started = true;
            let curves = [Curve::new("y = a*sin(b*x + t)", 0), Curve::new("y = x^2/6 - 1", 1)]
                .into_iter().collect::<Result<Vec<_>, _>>();
            match curves.and_then(|curves| self.apply_curves(cx, curves)) {
                Ok(()) => self.select(cx, 0),
                Err(e) => self.message = e,
            }
        }
        while let Some(step) = self.view.draw_walk(cx, scope, walk).step() {
            if step.borrow::<TurtleStep>().is_some() {
                let rect = cx.turtle().rect();
                self.draw_graph(cx, rect);
            } else if let Some(mut list) = step.as_portal_list().borrow_mut() {
                self.draw_list(cx, &mut list);
            }
        }
        DrawStep::done()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn equation_forms_share_the_numerical_program() {
        let vars = Vars { x: 2.0, y: 1.0, ..Default::default() };
        assert_eq!(parse_curve("y = 3x + 1").unwrap().eval(&vars)[0], 7.0);
        let ring = Curve::new("x^2 + y^2 = 5", 0).unwrap();
        assert_eq!(ring.kind, Kind::Implicit);
        assert_eq!(ring.value(2.0, 1.0, vars), 0.0);
        let region = Curve::new("y ≤ 2*x", 0).unwrap();
        assert_eq!(region.kind, Kind::Below);
        assert!(region.value(2.0, 1.0, vars) < 0.0);
        let polar = Curve::new("r = 3*cos(θ)", 1).unwrap();
        assert_eq!(polar.sample(0.0, vars), dvec2(3.0, 0.0));
        let pair = Curve::new("(cos(t), sin(t))", 2).unwrap();
        assert!((pair.sample(PI, vars) - dvec2(-1.0, 0.0)).length() < 1e-10);
        assert!(parse_curve("(1, 2, 3)").is_err());
        assert!(parse_curve("y = (x, x)").is_err());
        assert!(parse_curve("x = 0 }").is_err());
        assert!(parse_curve("  y = bad").unwrap_err().contains("6..9"));
        assert!(parse_curve("x ≤ bad").unwrap_err().contains("6..9"));
        assert_eq!(parse_curve("x < 0 ? -x : x").unwrap().eval(&vars)[0], 2.0);
    }

    #[test]
    fn numerical_inspector_distinguishes_poles_and_stationary_points() {
        let f = |x: f64| x * x - 2.0;
        assert!((root(&f, 1.0, 2.0).unwrap() - 2f64.sqrt()).abs() < 1e-9);
        assert!(root(&|x| 1.0 / x, -1.0, 1.0).is_none());
        assert!((derivative(&f, 1.25) - 2.5).abs() < 1e-8);
        assert!((curvature(&f, 1.25) - 2.0).abs() < 1e-6);
        assert!((integral(&f64::sin, 0.0, PI).unwrap() - 2.0).abs() < 1e-9);
        assert!((integral(&f, 3.0, 0.0).unwrap() + 3.0).abs() < 1e-9);
        assert!(integral(&|x| 1.0 / x, -1.0, 1.0).is_none());

        let curves = [Curve::new("x^2-2", 0).unwrap(), Curve::new("x", 1).unwrap()];
        let result = analyze(&curves, Vars::default(), Camera::default(), dvec2(640.0, 480.0), Some((1, 0.0, 2.0)));
        assert_eq!(result.area, Some(2.0));
        let contains = |name, x: f64| result.marks.iter().any(|m| m.name == name && (m.point.x - x).abs() < 1e-6);
        assert!(contains("Root", -2f64.sqrt()));
        assert!(contains("Minimum", 0.0));
        assert!(contains("Intersection", 2.0));
        assert!(contains("Intersection", -1.0));
    }

    #[test]
    fn zoom_preserves_the_world_point_under_the_cursor() {
        let mut camera = Camera::default();
        let pointer = dvec2(312.0, -117.0);
        let before = camera.world(pointer);
        for factor in [3.0, 0.03125, 2.0, 1e10] {
            camera.magnify(pointer, factor);
            assert!((before - camera.world(pointer)).length() < 1e-11);
            assert!((camera.local(before, dvec2(800.0, 600.0)) - pointer - dvec2(400.0, 300.0)).length() < 1e-6);
        }
    }

    #[test]
    fn plot_resizes_and_keeps_the_last_curve_on_bad_input() {
        let mut cx = Cx::new(Box::new(|_, _| {}));
        cx.init_cx_os();
        let widget = cx.with_vm(|vm| {
            makepad_widgets::script_mod(vm);
            crate::lab_controls::script_mod(vm);
            crate::lab_shader::script_mod(vm);
            super::script_mod(vm);
            let value = script_eval!(vm, { mod.widgets.CalcPlot{} });
            let widget = WidgetRef::script_from_value(vm, value);
            let errors = vm.take_errors();
            assert!(errors.is_empty(), "{errors:?}");
            widget
        });
        let mut target = makepad_widgets::ui_checks::UiCheckTarget::new(&mut cx);
        for size in [dvec2(360.0, 620.0), dvec2(1100.0, 740.0)] {
            target.draw(&mut cx, &widget, size);
            let plot = widget.borrow::<CalcPlot>().unwrap();
            assert!(plot.message.is_empty(), "{}", plot.message);
            let rect = plot.draw_plot.area().rect(&cx);
            assert!(rect.size.x > size.x * 0.9 && rect.size.y > size.y * 0.5, "{rect:?}");
        }
        let mut plot = widget.borrow_mut::<CalcPlot>().unwrap();
        let formula = plot.text_input(&cx, ids!(formula));
        formula.set_text(&mut cx, "r = 3*cos(5*theta)");
        plot.edit(&mut cx).unwrap();
        assert_eq!(plot.curves[0].kind, Kind::Polar);
        let compiled = plot.compiled.clone();
        formula.set_text(&mut cx, "sin(");
        assert!(plot.edit(&mut cx).is_err());
        assert_eq!(plot.compiled, compiled);
        assert_eq!(plot.curves[0].source, "r = 3*cos(5*theta)");
        plot.pause(&mut cx);
    }

    #[test]
    fn splash_compiles_all_equation_families_together() {
        let curves: Vec<_> = [
            "y=a*sin(b*x+t)", "y=x^2/6-1", "x^2+y^2=4", "y < x", "y >= 0",
            "r=2*cos(theta*3+t)", "(cos(2*t),sin(3*t))",
        ].iter().enumerate().map(|(i, s)| Curve::new(s, i).unwrap()).collect();
        let (plot, segments) = shaders(&curves).unwrap();
        let mut cx = Cx::new(Box::new(|_, _| {}));
        cx.init_cx_os();
        cx.with_vm(|vm| {
            makepad_widgets::script_mod(vm);
            crate::lab_controls::script_mod(vm);
            crate::lab_shader::script_mod(vm);
            super::script_mod(vm);
            let errors = vm.take_errors();
            assert!(errors.is_empty(), "{errors:?}");
            crate::lab_shader::check_shader(vm, &plot).unwrap();
            crate::lab_shader::check_shader(vm, &segments).unwrap();
        });
    }
}
