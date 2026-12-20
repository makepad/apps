//! Surface lab. Scalar fields are traced in a clipped cube. A parametric
//! equation displaces a reusable indexed UV grid in a depth-tested pass.
use crate::lab_controls::Params;
use crate::lab_shader::apply_shader;
use crate::math_ir::{compile, BytecodeProgram, Vars};
use makepad_widgets::*;

struct Preset {
    name: &'static str,
    equation: &'static str,
    radius: f32,
    bounds: [&'static str; 4],
}

const CYCLE: [&str; 4] = ["0", "tau", "0", "tau"];
const STRIP: [&str; 4] = ["0", "tau", "-1", "1"];

const PRESETS: &[Preset] = &[
    Preset {
        name: "Ripple", radius: 3.0, bounds: CYCLE,
        equation: "z = a*cos(5*sqrt(x*x+y*y) - t) / (1 + 0.3*(x*x+y*y))",
    },
    Preset {
        name: "Saddle", radius: 2.5, bounds: CYCLE,
        equation: "z = (a*x^2 - b*y^2)/3",
    },
    Preset {
        name: "Sinc hat", radius: 3.0, bounds: CYCLE,
        equation: "z = 1.8*a*(r < 0.0001 ? 1 : sin(4*r)/(4*r))",
    },
    Preset {
        name: "Gyroid", radius: 3.15, bounds: CYCLE,
        equation: "sin(x)*cos(y) + sin(y)*cos(z) + sin(z)*cos(x) = 0.3*sin(t)*a",
    },
    Preset {
        name: "Schwarz P", radius: 3.15, bounds: CYCLE,
        equation: "cos(x) + cos(y) + cos(z) = a-1",
    },
    Preset {
        name: "Torus", radius: 2.7, bounds: CYCLE,
        equation: "((1.8+0.7*a*cos(v))*cos(u), (1.8+0.7*a*cos(v))*sin(u), 0.7*a*sin(v))",
    },
    Preset {
        name: "Möbius strip", radius: 2.6, bounds: STRIP,
        equation: "((1.7+0.75*v*cos(u/2))*cos(u), (1.7+0.75*v*cos(u/2))*sin(u), 0.75*v*sin(u/2))",
    },
    Preset {
        name: "Klein bottle", radius: 3.5, bounds: CYCLE,
        equation: "((2+cos(u/2)*sin(v)-sin(u/2)*sin(2*v))*cos(u), (2+cos(u/2)*sin(v)-sin(u/2)*sin(2*v))*sin(u), sin(u/2)*sin(v)+cos(u/2)*sin(2*v))",
    },
    Preset {
        name: "Spherical harmonic", radius: 1.15, bounds: ["0", "tau", "0", "pi"],
        equation: "(sin(v)^3*cos(3*u)*cos(u), sin(v)^3*cos(3*u)*sin(u), sin(v)^2*cos(3*u)*cos(v))",
    },
    Preset {
        name: "Heart", radius: 1.4, bounds: CYCLE,
        equation: "(x^2 + 2.25*y^2 + z^2 - 1)^3 - (x^2 + 0.1125*y^2)*z^3 = 0",
    },
    Preset {
        name: "Helicoid", radius: 2.1, bounds: ["-tau", "tau", "-2", "2"],
        equation: "(v*cos(u+t), v*sin(u+t), 0.3*a*u)",
    },
    Preset {
        name: "Mandelbulb", radius: 1.3, bounds: CYCLE,
        equation: "mandelbulb(x,y,z) = 0",
    },
    Preset {
        name: "Shell", radius: 2.4, bounds: ["0", "tau", "0", "4*pi"],
        equation: "((0.7+0.3*cos(u))*v*cos(v)/6, (0.7+0.3*cos(u))*v*sin(v)/6, 1.6-0.21*v+v*sin(u)/20)",
    },
];

#[derive(Default, Debug, PartialEq, Eq, Clone, Copy)]
enum Family {
    #[default]
    Height,
    Implicit,
    Parametric,
}

impl Family {
    fn label(self) -> &'static str {
        match self {
            Self::Height => "Height   z = f(x,y)",
            Self::Implicit => "Implicit   F(x,y,z) = 0",
            Self::Parametric => "Parametric   (x,y,z)",
        }
    }
}

/// A top-level equation is different from a comparison inside a formula.
fn equation_separator(source: &str) -> Option<usize> {
    let mut depth = 0i32;
    for (i, ch) in source.char_indices() {
        match ch {
            '(' => depth += 1,
            ')' => depth -= 1,
            '=' if depth == 0 && !source[..i].ends_with(['<', '>', '!', '='])
                && !source[i + 1..].starts_with('=') => return Some(i),
            _ => {}
        }
    }
    None
}

fn surface(source: &str) -> Result<(Family, BytecodeProgram), String> {
    let (family, program) = if let Some(i) = equation_separator(source) {
        let (lhs, rhs) = (&source[..i], &source[i + 1..]);
        if lhs.trim() == "z" {
            let code = compile(rhs).map_err(|mut err| {
                err.span = err.span.start + i + 1..err.span.end + i + 1;
                err.to_string()
            })?;
            (Family::Height, code)
        } else {
            let code = if rhs.trim() == "0" {
                compile(lhs).map_err(|err| err.to_string())?
            } else {
                let residual = format!("({lhs})-({rhs})");
                compile(&residual).map_err(|mut err| {
                    let offset = if err.span.start <= i + 1 { 1 } else { 3 };
                    err.span = err.span.start.saturating_sub(offset)..err.span.end.saturating_sub(offset);
                    err.to_string()
                })?
            };
            (Family::Implicit, code)
        }
    } else {
        let code = compile(source).map_err(|err| err.to_string())?;
        if code.channels == 3 {
            return Ok((Family::Parametric, code));
        }
        (Family::Height, code)
    };
    if program.channels != 1 {
        return Err("Enter a scalar equation or three coordinates (x(u,v), y(u,v), z(u,v))".into());
    }
    Ok((family, program))
}

/// Height programs return z, implicit programs the signed residual, and
/// parametric programs the three world coordinates.
pub fn parse_surface(source: &str) -> Result<BytecodeProgram, String> {
    surface(source).map(|(_, code)| code)
}

fn shader_source(family: Family, program: &BytecodeProgram) -> Result<String, String> {
    let expression = program.shader().map_err(|err| err.to_string())?;
    let (base, method, result) = match family {
        Family::Height => ("DrawSurface3d", "residual: fn(p: vec3) -> float", format!("z - ({expression})")),
        Family::Implicit if program.is_distance_estimate() => ("CalcDistanceSurface", "residual: fn(p: vec3) -> float", expression),
        Family::Implicit => ("DrawSurface3d", "residual: fn(p: vec3) -> float", expression),
        Family::Parametric => ("CalcSurfaceMesh", "point: fn(p: vec3) -> vec3", expression),
    };
    // Only the typed emitter's output reaches the shader VM.
    Ok(format!(r#"use mod.std.*
use mod.pod.*
use mod.math.*
use mod.shader.*
use mod.draw
mod.draw.{base}{{
    {method}{{
        let x = p.x
        let y = p.y
        let z = p.z
        let u = x
        let v = y
        let r = length(p.xy)
        let theta = atan2(y, x)
        let z_re = x
        let z_im = y
        let a = self.params.x
        let b = self.params.y
        let c = self.params.z
        let d = self.params.w
        let t = self.style.z
        let phase = fract(t)
        let f = 0.0
        let sr = 0.0
        return {result}
    }}
}}"#))
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Script, ScriptHook)]
#[repr(u32)]
pub enum SurfaceMap {
    #[pick]
    #[default]
    Viridis = 0,
    Plasma = 1,
    Turbo = 2,
    Normal = 3,
    Clay = 4,
    Iridescent = 5,
}

const MAPS: [SurfaceMap; 6] = [
    SurfaceMap::Viridis, SurfaceMap::Plasma, SurfaceMap::Turbo,
    SurfaceMap::Normal, SurfaceMap::Clay, SurfaceMap::Iridescent,
];

#[derive(Script, ScriptHook)]
#[repr(C)]
pub struct DrawSurface3d {
    #[deref]
    draw_super: DrawQuad,
}

#[derive(Script, ScriptHook)]
#[repr(C)]
pub struct DrawSurfaceGuide {
    #[deref]
    draw_super: DrawQuad,
    #[live]
    ends: Vec4f,
    #[live]
    ink: Vec4f,
}

script_mod! {
    use mod.prelude.widgets.*
    use mod.widgets.*
    use mod.math.*
    use mod.shader.*
    use mod.draw

    let SurfaceMap = set_type_default() do #(SurfaceMap::script_api(vm))
    mod.draw.DrawSurface3d = set_type_default() do #(DrawSurface3d::script_shader(vm)){
        ..mod.draw.DrawMathShader
        alpha_blend: true
        // Wire, contours, time, domain radius.
        style: uniform(vec4(0.0, 0.0, 0.0, 3.0))
        // Pan in logical pixels, pixels per world unit, perspective strength.
        projection: uniform(vec4(0.0, 0.0, 1.0, 0.0))
        right_dir: uniform(vec3(1.0, 0.0, 0.0))
        up_dir: uniform(vec3(0.0, 1.0, 0.0))
        eye_dir: uniform(vec3(0.0, 0.0, 1.0))
        palette: instance(SurfaceMap.Viridis)

        residual: fn(p: vec3) -> float { return p.z }
        isoline: fn(q: float) -> float {
            let delta = abs(fract(q + 0.5) - 0.5)
            let width = max(abs(dFdx(q)) + abs(dFdy(q)), 0.00001)
            return (1.0 - smoothstep(0.15, 1.1, delta/width)) * (1.0 - smoothstep(0.22, 0.5, width))
        }
        tint: fn(h: float, n: vec3, facing: float) -> vec3 {
            var low = vec3(0.27, 0.01, 0.33)
            var lower = vec3(0.23, 0.32, 0.55)
            var middle = vec3(0.13, 0.57, 0.55)
            var upper = vec3(0.37, 0.79, 0.38)
            var high = vec3(0.99, 0.91, 0.14)
            match self.palette {
                SurfaceMap.Plasma => {
                    low = vec3(0.05, 0.03, 0.53)
                    lower = vec3(0.49, 0.01, 0.66)
                    middle = vec3(0.80, 0.28, 0.47)
                    upper = vec3(0.97, 0.58, 0.25)
                    high = vec3(0.94, 0.98, 0.13)
                }
                SurfaceMap.Turbo => {
                    low = vec3(0.19, 0.07, 0.23)
                    lower = vec3(0.16, 0.74, 0.92)
                    middle = vec3(0.64, 0.99, 0.23)
                    upper = vec3(0.98, 0.51, 0.13)
                    high = vec3(0.48, 0.02, 0.01)
                }
                SurfaceMap.Normal => { return n * 0.5 + vec3(0.5) }
                SurfaceMap.Clay => { return vec3(0.86, 0.74, 0.64) }
                SurfaceMap.Iridescent => {
                    return vec3(0.68) + cos(vec3(0.5, 2.6, 4.7) + vec3(facing*8.0 + h*4.0))*0.31
                }
                _ => {}
            }
            var rgb = mix(low, lower, clamp(4.0*h, 0.0, 1.0))
            rgb = mix(rgb, middle, clamp(4.0*h - 1.0, 0.0, 1.0))
            rgb = mix(rgb, upper, clamp(4.0*h - 2.0, 0.0, 1.0))
            return mix(rgb, high, clamp(4.0*h - 3.0, 0.0, 1.0))
        }
        shade: fn(p: vec3, normal: vec3, view: vec3, grid: vec2, ao: float) -> vec4 {
            var n = normal
            if dot(view, n) < 0.0 { n = -n }
            let facing = clamp(dot(view, n), 0.0, 1.0)
            let key = normalize(vec3(-0.45, -0.75, 1.0))
            let fill = normalize(vec3(0.7, 0.5, 0.35))
            let light = 0.38 + 0.55*max(dot(n, key), 0.0) + 0.32*max(dot(n, fill), 0.0)
            let gloss = 0.34*pow(max(dot(n, normalize(key+view)), 0.0), 42.0)
            let rim = 0.28*pow(1.0-facing, 3.0)
            let h = clamp(0.5 + p.z / self.style.w, 0.0, 1.0)
            let col = self.tint(h, n, facing) * (ao*light) + vec3(gloss + rim)
            let wire = max(self.isoline(grid.x), self.isoline(grid.y)) * self.style.x
            let rings = self.isoline(9.0*p.z/self.style.w) * self.style.y
            return vec4(mix(col * (1.0-0.5*wire), vec3(1.0), 0.68*rings), 1.0)
        }

        // Bracket arbitrary implicit equations rather than assuming a unit
        // Lipschitz bound as a signed distance field would permit.
        trace: fn(ro: vec3, rd: vec3, near_t: float, far_t: float) -> float {
            let span = far_t - near_t
            var start = near_t
            var value = self.residual(ro + rd*start)
            for i in 0..80 {
                let stride = clamp(abs(value)*0.35, span/80.0, span/42.0)
                let end_t = min(far_t, start + stride)
                let next_value = self.residual(ro + rd*end_t)
                if value*next_value <= 0.0 {
                    var lo = start
                    var hi = end_t
                    var fl = value
                    var fh = next_value
                    for j in 0..5 {
                        let mid = 0.5*(lo+hi)
                        let fm = self.residual(ro+rd*mid)
                        if fm*fl <= 0.0 {
                            hi = mid
                            fh = fm
                        } else {
                            lo = mid
                            fl = fm
                        }
                    }
                    let fraction = abs(fl) / max(abs(fl)+abs(fh), 0.000000000001)
                    let root = mix(lo,hi,fraction)
                    // Reject poles that reverse sign without approaching zero.
                    if abs(self.residual(ro+rd*root)) <= max(abs(value),abs(next_value))*0.1+0.000001 {
                        return root
                    }
                }
                if end_t >= far_t { break }
                start = end_t
                value = next_value
            }
            return -1.0
        }
        occ: fn(p: vec3, n: vec3, slope: float, gap: float) -> float {
            let separation = abs(self.residual(p + n*gap)) / slope
            return 1.0 - clamp(separation/gap, 0.0, 1.0)
        }
        pixel: fn() {
            let radius = self.style.w
            let uv = ((self.pos - vec2(0.5))*self.rect_size - self.projection.xy)/self.projection.z
            let offset = self.right_dir*uv.x - self.up_dir*uv.y
            let ro = self.eye_dir*(4.5*radius) + offset*(1.0-self.projection.w)
            let rd = normalize(offset*self.projection.w - self.eye_dir*(4.5*radius))

            // Slab intersection with the world-space domain cube.
            let inv = (step(vec3(0.0),rd)*2.0-vec3(1.0))/max(abs(rd), vec3(0.0000001))
            let ta = (-vec3(radius)-ro)*inv
            let tb = (vec3(radius)-ro)*inv
            let lower = min(ta,tb)
            let upper = max(ta,tb)
            let near_t = max(max(lower.x, lower.y), lower.z)
            let far_t = min(min(upper.x, upper.y), upper.z)
            if near_t >= far_t { return vec4(0.0) }
            let hit = self.trace(ro, rd, near_t, far_t)
            if hit < 0.0 { return vec4(0.0) }

            let p = ro + rd*hit
            let eps = radius*0.00045
            let delta = vec3(eps, 0.0, 0.0)
            let grad = vec3(
                self.residual(p+delta) - self.residual(p-delta),
                self.residual(p+delta.yxz) - self.residual(p-delta.yxz),
                self.residual(p+delta.yzx) - self.residual(p-delta.yzx)
            )
            if dot(grad,grad) == 0.0 { return vec4(0.0) }
            let slope = max(length(grad)/(2.0*eps), 0.000001)
            var n = normalize(grad)
            if dot(rd,n) > 0.0 { n = -n }
            let ao = 1.0 - 0.18*self.occ(p,n,slope,0.03*radius) - 0.12*self.occ(p,n,slope,0.07*radius)
                - 0.09*self.occ(p,n,slope,0.15*radius)
            var grid = p.xy
            if abs(n.z) < 0.45 {
                grid = p.xz
                if abs(n.x) > abs(n.y) { grid = p.yz }
            }
            return self.shade(p,n,-rd,grid*(8.0/radius),ao)
        }
    }

    mod.draw.CalcDistanceSurface = mod.draw.DrawSurface3d{
        // Stop just outside the fractal, where the distance gradient is
        // continuous. Resolve details down to a fraction of a screen pixel.
        trace: fn(ro: vec3, rd: vec3, near_t: float, far_t: float) -> float {
            let epsilon = 0.4/(self.projection.z*self.draw_pass.dpi_factor)
            var depth = near_t
            for i in 0..80 {
                let gap = self.residual(ro+rd*depth)
                if gap <= epsilon { return depth }
                depth += gap*0.85
                if depth >= far_t { break }
            }
            return -1.0
        }
    }

    mod.draw.CalcSurfaceMesh = mod.draw.DrawSurface3d{
        alpha_blend: false
        cull_mode: @None
        uv_bounds: uniform(vec4(0.0, 0.0, 1.0, 1.0))
        surface_normal: varying(vec3f)
        point: fn(p: vec3) -> vec3 { return p }
        map_uv: fn(uv: vec2) -> vec3 {
            let q = self.uv_bounds.xy + uv*self.uv_bounds.zw
            return self.point(vec3(q, 0.0))
        }
        vertex: fn() {
            let uv = self.geom.pos
            let p = self.map_uv(uv)
            let h = vec2(0.0005, 0.0)
            let du = self.map_uv(uv+h) - self.map_uv(uv-h)
            let dv = self.map_uv(uv+h.yx) - self.map_uv(uv-h.yx)
            let normal = cross(du,dv)
            // At a pole the whole last row can map to a single point.
            self.surface_normal = normal / max(length(normal),0.000000000001)
            self.pos = uv
            self.world = vec4(p,1.0)
            let depth = dot(p,self.eye_dir)/self.style.w
            let w = 1.0 - depth*self.projection.w/4.5
            let q = vec2(dot(p,self.right_dir),dot(p,self.up_dir))*self.projection.z
            let screen = q + vec2(self.projection.x,-self.projection.y)*w
            self.vertex_pos = vec4(screen*2.0/self.rect_size, 0.5*w-depth/6.0, w)
        }
        fragment: fn() {
            let p = self.world.xyz
            let view = normalize(self.eye_dir*(4.5*self.style.w)-p*self.projection.w)
            let normal = self.surface_normal / max(length(self.surface_normal),0.000001)
            self.fb0 = self.shade(p,normal,view,self.pos*24.0,1.0)
        }
    }

    set_type_default() do #(DrawSurfaceGuide::script_shader(vm)){
        ..mod.draw.DrawQuad
        pixel: fn() {
            let delta = self.ends.zw - self.ends.xy
            let p = self.pos*self.rect_size - self.ends.xy
            let k = clamp(dot(p,delta)/max(dot(delta,delta),0.00001),0.0,1.0)
            let alpha = (1.0 - smoothstep(0.1,1.15,length(p-delta*k))) * self.ink.a
            return vec4(self.ink.rgb*alpha,alpha)
        }
    }

    mod.widgets.CalcSurfaceCanvas = set_type_default() do #(CalcSurfaceCanvas::register_widget(vm)){
        width: Fill height: Fill
        draw_image +: {
            image: texture_2d(float)
            pixel: fn(){ return self.image.sample(self.pos) }
        }
        draw_back +: {
            base: uniform(theme.color_bg_container)
            tint: uniform(theme.color_inset)
            pixel: fn(){
                let p = self.pos - vec2(0.5)
                return vec4(mix(self.base.rgb,self.tint.rgb,0.22+dot(p,p)),1.0)
            }
        }
        draw_label +: {color: theme.color_text text_style: theme.font_bold{font_size: 11}}
        axis_color: theme.color_text
    }

    let Pick = DropDown{height: 34 margin: 0 align: Align{y: 0.5}}
    let Bound = CalcLabInput{width: 66}
    mod.widgets.CalcSurface = set_type_default() do #(CalcSurface::register_widget(vm)){
        width: Fill height: Fill flow: Down spacing: 5
        CalcLabRow{
            surface_preset := Pick{width: 156 labels: ["Ripple"]}
            surface_map := Pick{width: 116 labels: ["Viridis"]}
            surface_lens := Pick{width: 132 labels: ["Perspective" "Orthographic"]}
            surface_grid := CalcLabButton{text: "Grid"}
            surface_contours := CalcLabButton{text: "Contours"}
            surface_box := CalcLabButton{text: "Box"}
            surface_axes := CalcLabButton{text: "Axes"}
            surface_smaller := CalcLabButton{text: "−"}
            surface_larger := CalcLabButton{text: "+"}
            surface_reset := CalcLabButton{text: "Reset view"}
        }
        surface_formula := CalcLabInput{width: Fill}
        CalcLabRow{
            surface_kind := CalcLabLabel{text: "Height"}
            CalcLabLabel{text: "Radius"}
            surface_radius := Bound{}
            surface_uv := View{
                width: Fit height: 36 flow: Right spacing: 6 align: Align{y: 0.5}
                CalcLabLabel{text: "u"}
                u_min := Bound{}
                CalcLabLabel{text: "to"}
                u_max := Bound{}
                CalcLabLabel{text: "v"}
                v_min := Bound{}
                CalcLabLabel{text: "to"}
                v_max := Bound{}
            }
            CalcLabLabel{text: "Drag to orbit   ·   Shift-drag to pan   ·   Scroll to zoom"}
        }
        surface_errors := ScrollXView{
            width: Fill height: 24 visible: false flow: Right align: Align{y: 0.5}
            surface_error := CalcLabLabel{draw_text +: {color: theme.color_error}}
        }
        surface_canvas := CalcSurfaceCanvas{}
        params := CalcLabParams{}
    }
}

struct Camera {
    rotation: Quat,
    pan: Vec2d,
    zoom: f64,
}

impl Default for Camera {
    fn default() -> Self {
        Self {
            rotation: Quat::look_rotation(vec3(0.65, -0.9, 0.65), vec3(0., 0., 1.)),
            pan: dvec2(0., 0.),
            zoom: 1.0,
        }
    }
}

impl Camera {
    fn basis(&self) -> [Vec3f; 3] {
        [vec3(1.,0.,0.), vec3(0.,1.,0.), vec3(0.,0.,1.)]
            .map(|axis| self.rotation.rotate_vec3(&axis))
    }

    // A tangent hyperbola extends the sphere past the trackball's rim.
    fn trackball(rect: Rect, pos: Vec2d) -> Vec3f {
        let d = (pos - rect.center()) * (2.0 / rect.size.x.min(rect.size.y).max(1.0));
        let r = d.length();
        let z = if r*r < 0.5 { (1.0 - r*r).sqrt() } else { 0.5 / r };
        vec3(d.x as f32, -d.y as f32, z as f32).normalize()
    }

    fn orbit(&mut self, rect: Rect, from: Vec2d, to: Vec2d) {
        let a = Self::trackball(rect, from);
        let b = Self::trackball(rect, to);
        // Rotate the camera opposite to the grabbed point.
        let axis = Vec3f::cross(b, a);
        let turn = Quat { x: axis.x, y: axis.y, z: axis.z, w: 1.0 + a.dot(b) };
        if turn.length() > 0.000001 {
            self.rotation = Quat::multiply(&turn, &self.rotation).normalized();
        }
    }

    fn zoom_at(&mut self, pivot: Vec2d, factor: f64) {
        let next = (self.zoom * factor).clamp(0.02, 100.0);
        self.pan = pivot + (self.pan - pivot) * (next / self.zoom);
        self.zoom = next;
    }
}

#[derive(Clone, Copy, Default)]
struct Style {
    map: SurfaceMap,
    ortho: bool,
    grid: bool,
    contours: bool,
    axes: bool,
    bounding_box: bool,
}

#[derive(Clone, Copy)]
struct Domain {
    radius: f32,
    uv: [f32; 4],
}

impl Default for Domain {
    fn default() -> Self {
        Self { radius: 3., uv: [0., 0., std::f32::consts::TAU, std::f32::consts::TAU] }
    }
}

fn bound(text: &str) -> Result<f32, String> {
    let code = compile(text).map_err(|e| e.to_string())?;
    // A domain is constant across the whole pass, including animated frames.
    if code.channels != 1 || !code.is_constant() {
        return Err("Use a constant for the domain".into());
    }
    let n = code.eval(&Vars::default())[0] as f32;
    if !n.is_finite() { return Err("Use finite domain bounds".into()); }
    Ok(n)
}

// Each pair is a QuadVertex (two floats). The mesh lives for the lifetime
// of the canvas and is independent of the equation, camera and parameters.
fn uv_grid(cells: u32) -> (Vec<u32>, Vec<f32>) {
    let row = cells + 1;
    let mut vertices = Vec::with_capacity((2 * row * row) as usize);
    let mut indices = Vec::with_capacity((6 * cells * cells) as usize);
    for j in 0..row {
        for i in 0..row {
            vertices.extend([i as f32/cells as f32, j as f32/cells as f32]);
            if i < cells && j < cells {
                let k = j * row + i;
                indices.extend([k, k+1, k+row, k+1, k+row+1, k+row]);
            }
        }
    }
    (indices, vertices)
}

struct MeshTarget {
    pass: DrawPass,
    list: DrawList,
    image: Texture,
    geometry: Geometry,
}

impl MeshTarget {
    fn new(cx: &mut Cx) -> Self {
        let (indices, vertices) = uv_grid(96);
        let geometry = Geometry::new(cx);
        geometry.update(cx, indices, vertices);
        let image = Texture::new_with_format(cx, TextureFormat::RenderBGRAu8 {
            size: TextureSize::Auto, initial: true,
        });
        let depth = Texture::new_with_format(cx, TextureFormat::DepthD32 {
            size: TextureSize::Auto, initial: true,
        });
        let pass = DrawPass::new(cx);
        pass.set_color_texture(cx, &image, DrawPassClearColor::ClearWith(Vec4f::default()));
        pass.set_depth_texture(cx, &depth, DrawPassClearDepth::ClearWith(1.0));
        Self { pass, list: DrawList::new(cx), image, geometry }
    }

    fn draw(&mut self, cx: &mut Cx2d, rect: Rect, scene: &mut DrawQuad, image: &mut DrawQuad) {
        self.pass.set_size(cx, rect.size);
        cx.make_child_pass(&self.pass);
        let dpi = cx.current_dpi_factor();
        cx.begin_pass(&self.pass, Some(dpi));
        self.list.begin_always(cx);
        scene.rect_size = rect.size.into();
        scene.draw_vars.geometry_id = Some(self.geometry.geometry_id());
        if scene.draw_vars.can_instance() {
            let area = cx.add_instance(&mut scene.draw_vars);
            scene.draw_vars.area = cx.update_area_refs(scene.draw_vars.area, area);
        }
        self.list.end(cx);
        cx.end_pass(&self.pass);
        image.draw_vars.set_texture(0, &self.image);
        image.draw_abs(cx, rect);
        cx.set_pass_area(&self.pass, image.area());
    }
}

#[derive(Script, ScriptHook, Widget)]
pub struct CalcSurfaceCanvas {
    #[uid]
    uid: WidgetUid,
    #[walk]
    walk: Walk,
    #[redraw]
    #[live]
    draw_back: DrawQuad,
    #[live]
    draw_surface: DrawSurface3d,
    #[live]
    draw_image: DrawQuad,
    #[live]
    draw_guide: DrawSurfaceGuide,
    #[live]
    draw_label: DrawText,
    #[live]
    axis_color: Vec4f,
    #[rust]
    mesh: Option<MeshTarget>,
    #[rust]
    family: Family,
    #[rust]
    params: Vars,
    #[rust]
    domain: Domain,
    #[rust]
    camera: Camera,
    #[rust]
    style: Style,
    #[rust]
    pointer: Vec2d,
}

impl CalcSurfaceCanvas {
    fn scene(&mut self, cx: &mut Cx2d, rect: Rect) {
        let [right, up, eye] = self.camera.basis();
        let radius = self.domain.radius;
        let scale = (self.camera.zoom * 0.35 * rect.size.x.min(rect.size.y)) as f32 / radius;
        let perspective = if self.style.ortho { 0.0 } else { 1.0 };
        let pan = self.camera.pan;
        let v = self.params;
        let style = self.style;
        let vars = &mut self.draw_surface.draw_super.draw_vars;
        vars.set_uniform(cx, live_id!(params), &[v.a as f32, v.b as f32, v.c as f32, v.d as f32]);
        vars.set_uniform(cx, live_id!(style), &[style.grid as u8 as f32, style.contours as u8 as f32, v.t as f32, radius]);
        vars.set_uniform(cx, live_id!(projection), &[pan.x as f32, pan.y as f32, scale, perspective]);
        vars.set_uniform(cx, live_id!(right_dir), &[right.x, right.y, right.z]);
        vars.set_uniform(cx, live_id!(up_dir), &[up.x, up.y, up.z]);
        vars.set_uniform(cx, live_id!(eye_dir), &[eye.x, eye.y, eye.z]);
        vars.set_dyn_instance(cx, live_id!(palette), &[f32::from_bits(style.map as u32)]);
        if self.family == Family::Parametric {
            vars.set_uniform(cx, live_id!(uv_bounds), &self.domain.uv);
            let mesh = self.mesh.get_or_insert_with(|| MeshTarget::new(cx));
            mesh.draw(cx, rect, &mut self.draw_surface.draw_super, &mut self.draw_image);
        } else {
            self.draw_surface.draw_abs(cx, rect);
        }

        let project = |p: Vec3f| {
            let w = 1.0 - p.dot(eye)*perspective/(4.5*radius);
            rect.center() + pan + dvec2(p.dot(right) as f64, -p.dot(up) as f64) * (scale/w) as f64
        };
        let axes = [vec3(radius,0.,0.), vec3(0.,radius,0.), vec3(0.,0.,radius)];
        if style.bounding_box {
            for i in 0..3 {
                for a in [-1.0, 1.0] {
                    for b in [-1.0, 1.0] {
                        let corner = axes[(i+1)%3]*a + axes[(i+2)%3]*b;
                        self.guide(cx, rect, project(corner-axes[i]), project(corner+axes[i]), 0.28);
                    }
                }
            }
        }
        if style.axes {
            for (p, label) in axes.into_iter().zip(["X","Y","Z"]) {
                self.guide(cx, rect, project(p * -1.), project(p), 0.7);
                let pos = project(p*1.08) - dvec2(5., 8.);
                if (Rect { pos, size: dvec2(12., 16.) }).is_inside_of(rect) {
                    self.draw_label.draw_abs(cx, pos, label);
                }
            }
        }
    }

    fn guide(&mut self, cx: &mut Cx2d, rect: Rect, a: Vec2d, b: Vec2d, alpha: f32) {
        let bounds = Rect {
            pos: dvec2(a.x.min(b.x), a.y.min(b.y)),
            size: dvec2((a.x-b.x).abs(), (a.y-b.y).abs()),
        }.add_margin(dvec2(2.,2.)).clip((rect.pos, rect.pos + rect.size));
        if bounds.size.x <= 0. || bounds.size.y <= 0. { return; }
        let (p, q) = (a - bounds.pos, b - bounds.pos);
        self.draw_guide.ends = vec4(p.x as f32, p.y as f32, q.x as f32, q.y as f32);
        self.draw_guide.ink = self.axis_color;
        self.draw_guide.ink.w *= alpha;
        self.draw_guide.draw_abs(cx, bounds);
    }
}

impl Widget for CalcSurfaceCanvas {
    fn handle_event(&mut self, cx: &mut Cx, event: &Event, _scope: &mut Scope) {
        let area = self.draw_back.area();
        if !area.is_valid(cx) { return; }
        let rect = area.rect(cx);
        match event.hits(cx, area) {
            Hit::FingerHoverIn(_) | Hit::FingerUp(_) => cx.set_cursor(MouseCursor::Grab),
            Hit::FingerDown(e) => {
                self.pointer = e.abs;
                cx.set_cursor(MouseCursor::Grabbing);
            }
            Hit::FingerMove(e) => {
                if e.modifiers.shift {
                    self.camera.pan += e.abs - self.pointer;
                } else {
                    self.camera.orbit(rect, self.pointer, e.abs);
                }
                self.pointer = e.abs;
                area.redraw(cx);
            }
            Hit::FingerScroll(e) => {
                self.camera.zoom_at(e.abs - rect.center(), (-e.scroll.y*0.003).exp());
                area.redraw(cx);
            }
            Hit::FingerPinch(e) => {
                self.camera.zoom_at(e.abs - rect.center(), e.scale);
                area.redraw(cx);
            }
            _ => {}
        }
    }

    fn draw_walk(&mut self, cx: &mut Cx2d, _scope: &mut Scope, walk: Walk) -> DrawStep {
        let rect = self.draw_back.draw_walk(cx, walk);
        if rect.size.x > 1.0 && rect.size.y > 1.0 {
            self.scene(cx, rect);
        }
        DrawStep::done()
    }
}

#[derive(Script, ScriptHook, Widget)]
pub struct CalcSurface {
    #[deref]
    view: View,
    #[rust]
    params: Params,
    #[rust]
    initialized: bool,
    #[rust]
    edit_timer: Timer,
    #[rust]
    compiled: String,
}

impl CalcSurface {
    pub fn pause(&mut self, cx: &mut Cx) {
        self.params.pause(cx, &self.view);
        if !self.edit_timer.is_empty() {
            cx.stop_timer(self.edit_timer);
            self.edit_timer = Timer::empty();
            self.edit(cx);
        }
    }

    fn bounds() -> [&'static [LiveId]; 4] {
        [ids!(u_min), ids!(u_max), ids!(v_min), ids!(v_max)]
    }

    fn domain(&self, cx: &Cx, family: Family) -> Result<Domain, String> {
        let radius = bound(&self.text_input(cx, ids!(surface_radius)).text())?;
        if radius <= 0. || !(4.5*radius).is_finite() {
            return Err("Choose a positive, finite radius".into());
        }
        let mut domain = Domain { radius, ..Domain::default() };
        if family == Family::Parametric {
            let [u0,u1,v0,v1] = Self::bounds().map(|id| bound(&self.text_input(cx,id).text()));
            let (u0,u1,v0,v1) = (u0?,u1?,v0?,v1?);
            if u0 >= u1 || v0 >= v1 || !(u1-u0).is_finite() || !(v1-v0).is_finite() {
                return Err("Enter increasing, finite intervals for u and v".into());
            }
            domain.uv = [u0, v0, u1-u0, v1-v0];
        }
        Ok(domain)
    }

    fn setup(&mut self, cx: &mut Cx) {
        if !self.initialized {
            self.initialized = true;
            self.drop_down(cx, ids!(surface_preset))
                .set_labels(cx, PRESETS.iter().map(|p| p.name.to_string()).collect());
            self.drop_down(cx, ids!(surface_map))
                .set_labels(cx, MAPS.iter().map(|m| format!("{m:?}")).collect());

        }
    }

    pub(crate) fn load_formula(&mut self, cx: &mut Cx, source: &str) -> Result<(), String> {
        if !self.initialized {
            self.setup(cx);
            self.text_input(cx, ids!(surface_radius)).set_text(cx, "3");
            for (id, value) in Self::bounds().into_iter().zip(CYCLE) {
                self.text_input(cx, id).set_text(cx, value);
            }
        }
        self.text_input(cx, ids!(surface_formula)).set_text(cx, source);
        let result = self.compile_scene(cx);
        self.widget(cx, ids!(surface_errors)).set_visible(cx, result.is_err());
        if let Err(e) = &result { self.label(cx, ids!(surface_error)).set_text(cx,e); }
        self.view.redraw(cx);
        result
    }

    fn preset(&mut self, cx: &mut Cx, preset: &Preset) {
        if !self.edit_timer.is_empty() {
            cx.stop_timer(self.edit_timer);
            self.edit_timer = Timer::empty();
        }
        self.text_input(cx, ids!(surface_formula)).set_text(cx, preset.equation);
        self.text_input(cx, ids!(surface_radius)).set_text(cx, &preset.radius.to_string());
        for (id, value) in Self::bounds().into_iter().zip(preset.bounds) {
            self.text_input(cx, id).set_text(cx, value);
        }
        self.params.set(cx, &self.view, [1.,1.,1.,1.,0.]);
        if let Some(mut scene) = self.widget(cx, ids!(surface_canvas)).borrow_mut::<CalcSurfaceCanvas>() {
            scene.camera = Camera::default();
        }
        self.edit(cx);
    }

    fn compile_scene(&mut self, cx: &mut Cx) -> Result<(), String> {
        let source = self.text_input(cx, ids!(surface_formula)).text();
        let (family, program) = surface(&source)?;
        self.widget(cx, ids!(surface_uv)).set_visible(cx, family == Family::Parametric);
        self.label(cx, ids!(surface_kind)).set_text(cx, family.label());
        let domain = self.domain(cx, family)?;
        let canvas = self.widget(cx, ids!(surface_canvas));
        let Some(mut scene) = canvas.borrow_mut::<CalcSurfaceCanvas>() else {
            return Err("The surface view is unavailable".into());
        };
        if source != self.compiled {
            let shader = shader_source(family, &program)?;
            apply_shader(cx, &mut scene.draw_surface.draw_super, &shader)?;
            self.compiled = source;
        }
        scene.family = family;
        scene.domain = domain;
        scene.params = self.params.vars;
        Ok(())
    }

    fn edit(&mut self, cx: &mut Cx) {
        let error = self.compile_scene(cx).err();
        self.widget(cx, ids!(surface_errors)).set_visible(cx, error.is_some());
        if let Some(message) = error {
            self.label(cx, ids!(surface_error)).set_text(cx, &message);
        }
        self.view.redraw(cx);
    }

    fn actions(&mut self, cx: &mut Cx, actions: &Actions) {
        if let Some(preset) = self.drop_down(cx, ids!(surface_preset)).selected(actions).and_then(|i| PRESETS.get(i)) {
            self.preset(cx, preset);
            return;
        }
        for id in [ids!(surface_formula).as_slice(), ids!(surface_radius)].into_iter().chain(Self::bounds()) {
            let input = self.text_input(cx,id);
            let submit = input.returned(actions).is_some();
            if submit || input.changed(actions).is_some() {
                if !self.edit_timer.is_empty() { cx.stop_timer(self.edit_timer); }
                if submit {
                    self.edit_timer = Timer::empty();
                    self.edit(cx);
                } else {
                    self.edit_timer = cx.start_timeout(0.18);
                }
                return;
            }
        }
        let canvas = self.widget(cx, ids!(surface_canvas));
        // Complete widget lookups before borrowing the canvas. A mutable
        // subtree cannot participate in its parent's widget search.
        let Some(mut style) = canvas.borrow::<CalcSurfaceCanvas>().map(|scene| scene.style) else { return };
        let mut changed = false;
        for (id, flag, off, on) in [
            (ids!(surface_grid), &mut style.grid, "Grid", "Grid ✓"),
            (ids!(surface_contours), &mut style.contours, "Contours", "Contours ✓"),
            (ids!(surface_box), &mut style.bounding_box, "Box", "Box ✓"),
            (ids!(surface_axes), &mut style.axes, "Axes", "Axes ✓"),
        ] {
            let button = self.button(cx,id);
            if button.clicked(actions) {
                *flag = !*flag;
                button.set_text(cx, if *flag { on } else { off });
                changed = true;
            }
        }
        if let Some(map) = self.drop_down(cx, ids!(surface_map)).selected(actions).and_then(|i| MAPS.get(i)) {
            style.map = *map;
            changed = true;
        }
        if let Some(index) = self.drop_down(cx, ids!(surface_lens)).selected(actions) {
            style.ortho = index == 1;
            changed = true;
        }
        let reset = self.button(cx, ids!(surface_reset)).clicked(actions);
        let smaller = self.button(cx, ids!(surface_smaller)).clicked(actions);
        let larger = self.button(cx, ids!(surface_larger)).clicked(actions);
        if !changed && !reset && !smaller && !larger { return; }
        let Some(mut scene) = canvas.borrow_mut::<CalcSurfaceCanvas>() else { return };
        scene.style = style;
        if reset { scene.camera = Camera::default(); }
        if smaller || larger {
            scene.camera.zoom_at(Vec2d::default(), if smaller { 0.8 } else { 1.25 });
        }
        scene.draw_back.redraw(cx);
    }
}

impl Widget for CalcSurface {
    fn handle_event(&mut self, cx: &mut Cx, event: &Event, scope: &mut Scope) {
        self.view.handle_event(cx, event, scope);
        if !self.view.visible { return; }
        if self.params.handle(cx, &self.view, event) {
            if let Some(mut scene) = self.widget(cx, ids!(surface_canvas)).borrow_mut::<CalcSurfaceCanvas>() {
                scene.params = self.params.vars;
                scene.draw_back.redraw(cx);
            }
        }
        if self.edit_timer.is_event(event).is_some() {
            self.edit_timer = Timer::empty();
            self.edit(cx);
        }
        if let Event::Actions(actions) = event {
            self.actions(cx, actions);
        }
    }

    fn draw_walk(&mut self, cx: &mut Cx2d, scope: &mut Scope, walk: Walk) -> DrawStep {
        if !self.initialized && self.view.visible {
            self.setup(cx);
            self.preset(cx, &PRESETS[0]);
        }
        self.view.draw_walk(cx, scope, walk)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::{PI, TAU};

    #[test]
    fn overlay_buttons_update_the_canvas() {
        let mut cx = Cx::new(Box::new(|_, _| {}));
        cx.init_cx_os();
        let mut lab = cx.with_vm(|vm| {
            makepad_widgets::script_mod(vm);
            crate::script_mod(vm);
            CalcSurface::script_new_with_default(vm)
        });
        for id in [ids!(surface_grid),ids!(surface_axes),ids!(surface_contours),ids!(surface_box)] {
            let uid = lab.button(&cx,id).widget_uid();
            let actions = cx.capture_actions(|cx| cx.widget_action(uid, ButtonAction::Clicked(KeyModifiers::default())));
            lab.handle_event(&mut cx,&Event::Actions(actions),&mut Scope::empty());
            assert!(lab.button(&cx,id).text().contains('✓'), "{id:?}");
        }
        let canvas = lab.widget(&cx, ids!(surface_canvas));
        let style = canvas.borrow::<CalcSurfaceCanvas>().unwrap().style;
        assert!(style.grid && style.axes && style.contours && style.bounding_box);
    }

    #[test]
    fn height_residuals_and_domains() {
        let mut vars = Vars { x: 2., y: 1., z: 2., ..Default::default() };
        assert_eq!(parse_surface("z = x*x-y").unwrap().eval(&vars)[0], 3.);
        let sphere = parse_surface("x^2 + y^2 + z^2 = 9").unwrap();
        assert!(!sphere.is_distance_estimate());
        assert!(parse_surface("mandelbulb(x,y,z) = 0").unwrap().is_distance_estimate());
        assert!(!parse_surface("mandelbulb(2*x,y,z) = 0").unwrap().is_distance_estimate());
        assert_eq!(sphere.eval(&vars)[0], 0.);
        vars.z = 0.;
        assert!(sphere.eval(&vars)[0] < 0.);
        assert_eq!(parse_surface("z = x >= y ? x : y").unwrap().eval(&vars)[0], 2.);
        assert_eq!(parse_surface("z = foo").unwrap_err(), "Unknown variable or function 'foo' at bytes 4..7");
        for bad in ["z=(x,y)", "(u,v)", "(u,v,u*v,1)", "x = ", "z=foo()"] {
            assert!(parse_surface(bad).is_err(), "{bad}");
        }
        assert!((bound("4*pi").unwrap() as f64 - 2.*TAU).abs() < 1e-6);
        for bad in ["x", "2t", "1/0", "sqrt(-1)", "(1,2)"] {
            assert!(bound(bad).is_err());
        }
    }

    #[test]
    fn parametric_seams_and_indexed_grid() {
        let mobius = PRESETS.iter().find(|p| p.name == "Möbius strip").unwrap();
        let (family, code) = surface(mobius.equation).unwrap();
        assert_eq!(family, Family::Parametric);
        let point = |u,v| code.eval(&Vars {u,v,..Default::default()});
        let (first, last) = (point(0.,-0.8), point(TAU,0.8));
        for i in 0..3 { assert!((first[i] - last[i]).abs() < 1e-12); }
        assert!((point(PI,0.8)[2] - 0.6).abs() < 1e-12);

        let (indices, vertices) = uv_grid(96);
        assert_eq!(vertices.len(), 97*97*2);
        assert_eq!(indices.len(), 96*96*6);
        assert!(indices.iter().all(|i| *i < 97*97));
        assert_eq!(&vertices[vertices.len()-2..], &[1.,1.]);
    }

    #[test]
    fn arcball_preserves_orthogonality_and_zoom_anchor() {
        let mut camera = Camera::default();
        let initial = camera.rotation;
        let rect = Rect { pos: dvec2(10., 50.), size: dvec2(640.,320.) };
        let end = rect.center()+dvec2(185.,-80.);
        camera.orbit(rect,rect.center(),end);
        assert!(camera.rotation.dot(initial).abs() < 0.95);
        camera.orbit(rect,end,rect.center());
        assert!((camera.rotation.dot(initial).abs()-1.).abs() < 1e-5);
        for _ in 0..100 { camera.orbit(rect,rect.center(),end); }
        let [x,y,z] = camera.basis();
        assert!(x.dot(y).abs() < 1e-5);
        assert!((Vec3f::cross(x,y)-z).length() < 1e-5);
        let pivot = end - rect.center();
        camera.zoom_at(pivot,1.25);
        assert!(((pivot-camera.pan)*(1.0/camera.zoom)-pivot).length() < 1e-5);
    }

    #[test]
    fn presets_compile_to_splash_and_finite_samples() {
        let mut cx = Cx::new(Box::new(|_, _| {}));
        cx.init_cx_os();
        let mut lab = cx.with_vm(|vm| {
            makepad_widgets::script_mod(vm);
            crate::script_mod(vm);
            let errors = vm.take_errors();
            assert!(errors.is_empty(), "{errors:?}");
            for preset in PRESETS {
                for s in preset.bounds { bound(s).unwrap(); }
                let (family, program) = surface(preset.equation).unwrap();
                let sample = program.eval(&Vars {
                    x: 1., u: 1., r: 1., y: -1., v: 0.3, a: 1., b: 1., ..Default::default()
                });
                assert!(sample[..program.channels].iter().all(|n| n.is_finite()), "{}", preset.name);
                let shader = shader_source(family, &program).unwrap();
                if let Err(error) = crate::lab_shader::check_shader(vm, &shader) {
                    panic!("{} failed to compile: {error}",preset.name);
                }
            }
            CalcSurface::script_new_with_default(vm)
        });
        for (name, family) in [("Torus", Family::Parametric), ("Ripple", Family::Height)] {
            let preset = PRESETS.iter().find(|p| p.name == name).unwrap();
            lab.preset(&mut cx, preset);
            assert_eq!(lab.compiled, preset.equation, "{}", lab.label(&cx, ids!(surface_error)).text());
            let canvas = lab.widget(&cx, ids!(surface_canvas));
            let scene = canvas.borrow::<CalcSurfaceCanvas>().unwrap();
            assert_eq!(scene.family, family);
            assert_eq!(scene.draw_surface.draw_vars.options.alpha_blend, family == Family::Height);
        }
        lab.text_input(&cx, ids!(surface_formula)).set_text(&mut cx, "z = sin(");
        assert!(lab.compile_scene(&mut cx).is_err());
        assert_eq!(lab.compiled, PRESETS[0].equation);
    }
}
