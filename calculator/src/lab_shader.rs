//! Runtime Splash shaders. Only the math compiler can introduce user data
//! into the shader source, including for the editable fractal recurrence.
use crate::lab_controls::Params;
use crate::math_ir::{compile, compile_complex, BytecodeProgram};
use makepad_widgets::*;
use makepad_widgets::makepad_platform::shader_error;

fn evaluate_shader(vm: &mut ScriptVm, src: &str) -> Result<ScriptValue, String> {
    vm.capture_errors();
    let value = vm.eval_transient(ScriptMod::new("", "", "calc://math_shader", 0, 0, src, &[]));
    let errors = vm.take_errors();
    if !errors.is_empty() { return Err(errors.join("\n")); }
    if value.is_err() { return Err("Splash rejected the shader".into()); }
    Ok(value)
}

#[cfg(test)]
pub(crate) fn check_shader(vm: &mut ScriptVm, src: &str) -> Result<(), String> {
    let value = evaluate_shader(vm, src)?;
    check_value(vm, value)
}

fn check_value(vm: &mut ScriptVm, value: ScriptValue) -> Result<(), String> {
    let check = evaluate_shader(vm, "fn(s) { return mod.shader.test_compile_draw_errors(s) }")?;
    vm.capture_errors();
    let result = vm.call(check, &[value]);
    let errors = vm.take_errors();
    if !errors.is_empty() { return Err(errors.join("\n")); }
    let report = vm.heap().string_with(result, |_, text| text.to_string())
        .ok_or("Shader compiler did not return a report")?;
    if report.is_empty() { Ok(()) } else { Err(report) }
}

pub(crate) fn apply_shader(cx: &mut Cx, draw: &mut DrawQuad, src: &str) -> Result<(), String> {
    cx.with_vm(|vm| {
        let value = evaluate_shader(vm, src)?;
        check_value(vm, value)?;
        let prior = draw.draw_vars.clone();
        let _ = shader_error::take();
        vm.capture_errors();
        draw.script_apply(vm, &Apply::Eval, &mut Scope::default(), value);
        let shader = draw.draw_vars.shader_id_in(vm);
        let mut errors = vm.take_errors();
        errors.extend(shader_error::take());
        if !errors.is_empty() || shader.is_none() {
            draw.draw_vars = prior;
            if errors.is_empty() { return Err("No draw shader was produced".into()); }
            return Err(errors.join("\n"));
        }
        Ok(())
    })
}

#[derive(Script, ScriptHook)]
#[repr(C)]
struct DrawMathShader {
    #[deref]
    draw_super: DrawQuad,
}

script_mod! {
    use mod.prelude.widgets.*
    use mod.widgets.*
    use mod.math.*
    use mod.shader.*
    use mod.draw

    mod.draw.DrawMathShader = set_type_default() do #(DrawMathShader::script_shader(vm)){
        ..mod.draw.DrawQuad
        params: uniform(vec4(1.0))
        time: uniform(0.0)
        camera: uniform(vec4(0.0,0.0,1.0,1.0))
        real_power: fn(base: float, power: float) -> float {
            if base < 0.0 && floor(power) == power {
                let magnitude = pow(-base,power)
                if modf(abs(power),2.0) == 1.0 { return -magnitude }
                return magnitude
            }
            return pow(base,power)
        }
        cube_root: fn(x: float) -> float { return sign(x)*pow(abs(x),0.333333333) }
        gamma_value: fn(value: float) -> float {
            var n = value
            if value < 0.5 { n = 1.0-value }
            var product = 1.0
            for k in 0..8 {
                if n < 8.0 { product *= n
                    n += 1.0
                }
            }
            let z = 1.0/(n*n)
            let g = exp((n-0.5)*log(n)-n+0.918938533+(0.08333333-z*0.002777778)/n)/product
            if value < 0.5 { return 3.14159265/(sin(3.14159265*value)*g) }
            return g
        }
        hash21: fn(p: vec2) -> float {
            return fract(sin(dot(p,vec2(12.9898,78.233)))*43758.5453)
        }
        rot2: fn(p: vec2, angle: float) -> vec2 {
            return p*cos(angle)+vec2(-p.y,p.x)*sin(angle)
        }
        fbm: fn(p: vec2) -> float {
            var q = p
            var gain = 0.5
            var sum = 0.0
            for k in 0..5 {
                let b = floor(q)
                let s = fract(q)
                let w = s*s*(vec2(3.0)-2.0*s)
                let low = mix(self.hash21(b),self.hash21(b+vec2(1.0,0.0)),w.x)
                let high = mix(self.hash21(b+vec2(0.0,1.0)),self.hash21(b+vec2(1.0)),w.x)
                sum += gain*mix(low,high,w.y)
                gain *= 0.5
                q = self.rot2(q,0.643501109)*2.0
            }
            return sum
        }
        mandelbulb: fn(p: vec3) -> float {
            var q = p
            var slope = 1.0
            for k in 0..10 {
                let r = length(q)
                if r > 2.0 { return 0.5*log(r)*r/slope }
                let phi = 8.0*atan2(q.y,q.x)
                let theta = 8.0*acos(clamp(q.z/max(r,0.000000000001),-1.0,1.0))
                let k7 = pow(r,7.0)
                slope = 8.0*k7*slope+1.0
                q = p + k7*r*vec3(sin(theta)*cos(phi),sin(theta)*sin(phi),cos(theta))
            }
            return -1.0/slope
        }
        oklch2rgb: fn(p: vec3) -> vec3 {
            let lab = vec3(p.x,p.y*cos(p.z),p.y*sin(p.z))
            let lms = vec3(
                dot(lab,vec3(1.0,0.39633778,0.21580376)),
                dot(lab,vec3(1.0,-0.10556135,-0.06385417)),
                dot(lab,vec3(1.0,-0.08948418,-1.29148555)))
            let xyz = lms*lms*lms
            let rgb = vec3(
                dot(xyz,vec3(4.076742,-3.307711,0.230970)),
                dot(xyz,vec3(-1.268438,2.609757,-0.341319)),
                dot(xyz,vec3(-0.004196,-0.703419,1.707615)))
            let linear = clamp(rgb,vec3(0.0),vec3(1.0))
            return mix(linear*12.92,pow(linear,vec3(1.0/2.4))*1.055-vec3(0.055),step(vec3(0.0031308),linear))
        }
        cmul: fn(p: vec2, q: vec2) -> vec2 {
            return vec2(p.x*q.x - p.y*q.y, p.x*q.y + p.y*q.x)
        }
        cdiv: fn(p: vec2, q: vec2) -> vec2 {
            return self.cmul(p,vec2(q.x,-q.y)) / dot(q,q)
        }
        cexp: fn(p: vec2) -> vec2 { return exp(p.x) * vec2(cos(p.y), sin(p.y)) }
        cln: fn(p: vec2) -> vec2 { return vec2(log(length(p)),atan2(p.y,p.x)) }
        cpow: fn(p: vec2, q: vec2) -> vec2 {
            if dot(p,p) == 0.0 && q.y == 0.0 && q.x >= 0.0 {
                if q.x == 0.0 { return vec2(1.0,0.0) }
                return vec2(0.0)
            }
            return self.cexp(self.cmul(q,self.cln(p)))
        }
        csqrt: fn(p: vec2) -> vec2 { return self.cpow(p,vec2(0.5,0.0)) }
        csin: fn(p: vec2) -> vec2 { return vec2(sin(p.x)*cosh(p.y),cos(p.x)*sinh(p.y)) }
        ccos: fn(p: vec2) -> vec2 { return vec2(cos(p.x)*cosh(p.y),-sin(p.x)*sinh(p.y)) }

        hue: fn(h: float) -> vec3 {
            return 0.55 + 0.45*cos(vec3(h) + vec3(0.0,4.18879,2.094395))
        }
        hsv2rgb: fn(p: vec3) -> vec3 {
            let v = abs(fract(vec3(p.x) + vec3(0.0,0.666667,0.333333))*6.0 - vec3(3.0))
            return mix(vec3(1.0),clamp(v-vec3(1.0),vec3(0.0),vec3(1.0)),p.y)*p.z
        }
        domain: fn(w: vec2) -> vec4 {
            let hue = self.hue(atan2(w.y,w.x))
            let rings = fract(log2(max(length(w),0.000001)))
            let grid = abs(fract(w + vec2(0.5)) - vec2(0.5)) / max((abs(dFdx(w))+abs(dFdy(w))), vec2(0.00001))
            let ink = smoothstep(0.0,1.5,min(grid.x,grid.y))
            return vec4(hue*(0.6+0.4*rings)*(0.72+0.28*ink),1.0)
        }
        velocity: fn(p: vec2) -> vec2 { return vec2(0.0) }
        field: fn(p: vec2, unit: vec2) -> vec4 {
            let grid = (p-self.camera.xy)/(36.0*unit)
            let center = (floor(grid)+vec2(0.5))*36.0*unit+self.camera.xy
            let velocity = self.velocity(center)
            let speed = max(length(velocity),0.0001)
            let dir = vec2(velocity.x,-velocity.y)/speed
            let local = fract(grid) - vec2(0.5)
            let q = vec2(dot(dir,local),abs(dot(vec2(-dir.y,dir.x),local)))
            let shaft = max(abs(q.x)-0.3,q.y-0.024)
            let head = max(abs(q.x+q.y-0.31)-0.042,q.y-0.15)
            let aa = 1.0/(36.0*self.draw_pass.dpi_factor)
            let ink = 1.0 - smoothstep(-aa,aa,min(shaft,head))
            let flow = self.velocity(p)
            let dx = dFdx(flow)/dFdx(p.x)
            let dy = dFdy(flow)/dFdy(p.y)
            var shade = log(speed)*1.8+3.0
            if self.camera.w > 1.5 { shade = 3.0+2.0*atan(dx.y-dy.x) }
            else if self.camera.w > 0.5 { shade = 3.0+2.0*atan(dx.x+dy.y) }
            // Integrate a short streamline through the local linear field.
            var offset = vec2(0.0)
            var streak = 0.0
            for step in 0..8 {
                let tangent = flow+dx*offset.x+dy*offset.y
                let drift = tangent/max(length(tangent),0.0001)
                offset -= drift*unit.x*2.0
                let wave = (p+offset)/unit.x*0.52
                streak += sin(wave.x)*cos(wave.y)*cos(float(step)*0.45-self.time*4.0)
            }
            let light = 0.1+abs(streak)*0.065+ink*0.76*step(0.0002,speed)
            return vec4(self.hue(shade)*light,1.0)
        }
        pixel: fn(){ return vec4(0.0,0.0,0.0,1.0) }
    }

    mod.widgets.CalcShader = set_type_default() do #(CalcShader::register_widget(vm)){
        width: Fill height: Fill flow: Down spacing: 6
        CalcLabRow{
            shader_pick := DropDown{width: 148 height: 34 labels: ["Interference"]}
            shader_kind := DropDown{width: 144 height: 34 labels: ["Pixel formula" "Complex" "Fractal" "Vector field"]}
            field_color := DropDown{visible: false width: 140 height: 34 labels: ["Magnitude" "Divergence" "Curl"]}
            shader_reset := CalcLabButton{text: "Reset view"}
            shader_zoom_out := CalcLabButton{text: "−"}
            shader_zoom_in := CalcLabButton{text: "+"}
            shader_resolution := CalcLabButton{text: "1×"}
            shader_edit := CalcLabButton{text: "Hide editor"}
            shader_fps := CalcLabLabel{text: "Paused"}
        }
        shader_src := CalcLabInput{height: 66 is_multiline: true}
        shader_status := ScrollXView{
            width: Fill height: 22 flow: Right align: Align{y: 0.5}
            shader_note := CalcLabLabel{}
        }
        shader_frame := View{width: Fill height: Fill}
        params := CalcLabParams{}
        blit +: {
            image: texture_2d(float)
            pixel: fn(){ return self.image.sample(self.pos) }
        }
        normal_color: theme.color_text
        error_color: theme.color_error
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum Kind {
    #[default]
    Pixel, Domain, Fractal, Field,
}

use Kind::*;

const PRESETS: &[(&str, Kind, &str)] = &[
    ("Interference", Pixel, "vec4(0.5+0.5*sin(6*r-t), 0.5+0.5*cos(3*x+a*t), 0.6+0.4*sin(4*y-t), 1)"),
    ("Kaleidoscope", Pixel, "hsv2rgb(theta/pi+0.2*sin(7*r+t), 0.76, 0.75+0.25*cos(8*theta-a*t))"),
    ("Phase portrait", Domain, "(z^3-1)/(z^2+a*z+1)"),
    ("Sine lattice", Domain, "sin(z^2+t)/z"),
    ("Mandelbrot", Fractal, "z*z+x+i*y"),
    ("Julia", Fractal, "z*z+a+i*b"),
    ("Burning Ship", Fractal, "(abs(z_re)+i*abs(z_im))^2+x+i*y"),
    ("Newton", Fractal, "z-(z^3-1)/(3*z^2)"),
    ("Circulation", Field, "(-y+a*sin(t), x+b*cos(t))"),
    ("Pendulum", Field, "(y, -a*sin(x)-b*y)"),
    ("Clouds", Pixel, "oklch2rgb(0.4+0.5*fbm(x+0.2*t,y), 0.13, 4.3+0.4*sin(t+r))"),
];

pub(crate) fn shader_program(src: &str, complex: bool) -> Result<BytecodeProgram, String> {
    let src = src.trim().strip_prefix("return ").unwrap_or(src.trim()).trim_end_matches(';');
    let body = src.strip_prefix("hsv2rgb").or_else(|| src.strip_prefix("oklch2rgb")).unwrap_or(src);
    let p = if complex { compile_complex(body) } else { compile(body) }.map_err(|e| e.to_string())?;
    if src != body && p.channels != 3 { return Err("A color expects three components".into()); }
    Ok(p)
}

fn source(src: &str, kind: Kind, preset: usize) -> Result<String, String> {
    let p = shader_program(src, matches!(kind, Domain | Fractal))?;
    let expr = p.shader().map_err(|e| e.to_string())?;
    let body = match (kind, p.channels) {
        (Pixel, 4) => format!("let col = {expr}\nreturn vec4(col.rgb*col.a,col.a)"),
        (Pixel, 3) if src.contains("oklch2rgb") => format!("return vec4(self.oklch2rgb({expr}),1.0)"),
        (Pixel, 3) if src.contains("hsv2rgb") => format!("return vec4(self.hsv2rgb({expr}),1.0)"),
        (Pixel, 3) => format!("return vec4({expr},1.0)"),
        (Pixel, 1) => format!("return vec4(vec3({expr}),1.0)"),
        (Domain, 2) => format!("return self.domain({expr})"),
        (Domain, 1) => format!("return self.domain(vec2({expr},0.0))"),
        (Field, 2) => format!("return {expr}"),
        (Fractal, 2) => {
            let seed = if matches!(preset, 5 | 7) { "p" } else { "vec2(0.0)" };
            let stop = if preset == 7 {
                "if length(w-prev) < 0.0001 { return vec4(self.hue(atan2(w.y,w.x))*exp(-count*0.08),1.0) }"
            } else {
                "if dot(w,w) > 256.0 { return vec4(self.hue(3.0+0.22*(count-log2(log(length(w))))+0.2*t),1.0) }"
            };
            format!(r#"
                var w = {seed}
                var count = 0.0
                for n in 0..96 {{
                    let prev = w
                    let z_re = w.x
                    let z_im = w.y
                    w = {expr}
                    count += 1.0
                    {stop}
                }}
                return vec4(0.01,0.01,0.025,1.0)"#)
        }
        (Pixel, _) => return Err("Use vec4(r,g,b,a), vec3(r,g,b) or a single intensity".into()),
        (Field, _) => return Err("Enter the two components (P, Q)".into()),
        _ => return Err("Expected a complex number".into()),
    };
    let field = if kind == Field { "return self.field(p,unit)\n    }\n    velocity: fn(p: vec2) -> vec2 {" } else { "" };
    let complex = if kind == Fractal { "" } else { "let z_re = x\nlet z_im = y" };
    Ok(format!(r#"use mod.std.*
use mod.pod.*
use mod.math.*
use mod.shader.*
use mod.draw
mod.draw.DrawMathShader{{
    pixel: fn(){{
        let unit = vec2(1.0,-1.0)*self.camera.z/self.rect_size.y
        let p = (self.pos-vec2(0.5))*self.rect_size*unit+self.camera.xy
        {field}
        let x = p.x
        let y = p.y
        let r = length(p)
        let theta = atan2(y,x)
        let u = self.pos.x
        let v = self.pos.y
        let a = self.params.x
        let b = self.params.y
        let c = self.params.z
        let d = self.params.w
        let t = self.time
        let phase = fract(t)
        let f = 0.0
        let sr = 0.0
        let z = 0.0
        {complex}
        {body}
    }}
}}"#))
}

struct HalfResolution {
    pass: DrawPass,
    list: DrawList,
    image: Texture,
}

impl HalfResolution {
    fn new(cx: &mut Cx) -> Self {
        let image = Texture::new_with_format(cx, TextureFormat::RenderBGRAu8 {
            size: TextureSize::Auto, initial: true,
        });
        let pass = DrawPass::new(cx);
        pass.set_color_texture(cx, &image, DrawPassClearColor::ClearWith(Vec4f::default()));
        Self { pass, list: DrawList::new(cx), image }
    }

    fn draw(&mut self, cx: &mut Cx2d, rect: Rect, draw: &mut DrawQuad, blit: &mut DrawQuad) {
        self.pass.set_size(cx, rect.size);
        cx.make_child_pass(&self.pass);
        let dpi = cx.current_dpi_factor() * 0.5;
        cx.begin_pass(&self.pass, Some(dpi));
        self.list.begin_always(cx);
        draw.draw_abs(cx, Rect { pos: Vec2d::default(), size: rect.size });
        self.list.end(cx);
        cx.end_pass(&self.pass);
        blit.draw_vars.set_texture(0, &self.image);
        blit.draw_abs(cx, rect);
        cx.set_pass_area_with_origin(&self.pass, blit.area(), Vec2d::default());
    }
}

#[derive(Script, ScriptHook, Widget)]
pub struct CalcShader {
    #[deref] view: View,
    #[live] draw: DrawMathShader,
    #[live] blit: DrawQuad,
    #[live] normal_color: Vec4f,
    #[live] error_color: Vec4f,
    #[rust] params: Params,
    #[rust] ready: bool,
    #[rust] preset: usize,
    #[rust] kind: Kind,
    #[rust] field_color: usize,
    #[rust] center: Vec2d,
    #[rust(4.0)] scale: f64,
    #[rust] drag: Option<Vec2d>,
    #[rust] half: Option<HalfResolution>,
    #[rust] collapsed: bool,
    #[rust] fps_update: f64,
}

impl CalcShader {
    pub fn pause(&mut self, cx: &mut Cx) {
        self.params.pause(cx, &self.view);
    }

    pub(crate) fn load_formula(&mut self, cx: &mut Cx, text: &str) -> Result<(), String> {
        let domain = text.split(|c: char| !c.is_alphanumeric() && c != '_').any(|s| s == "z" || s == "i");
        let p = shader_program(text, domain)?;
        let index = if domain { 2 } else if p.channels == 2 { 8 } else { 0 };
        self.setup(cx);
        self.kind = PRESETS[index].1;
        self.preset = index;
        self.drop_down(cx, ids!(shader_pick)).set_selected_item(cx,index);
        self.drop_down(cx, ids!(shader_kind)).set_selected_item(cx,self.kind as usize);
        self.text_input(cx, ids!(shader_src)).set_text(cx,text);
        self.edit(cx,text)
    }

    fn setup(&mut self, cx: &mut Cx) {
        if !self.ready {
            self.ready = true;
            self.drop_down(cx, ids!(shader_pick)).set_labels(cx, PRESETS.iter().map(|p| p.0.to_string()).collect());
        }
    }

    fn edit(&mut self, cx: &mut Cx, text: &str) -> Result<(), String> {
        self.widget(cx, ids!(field_color)).set_visible(cx, self.kind == Field);
        let result = source(text, self.kind, self.preset)
            .and_then(|src| apply_shader(cx, &mut self.draw, &src));
        let note = self.label(cx, ids!(shader_note));
        match &result {
            Err(message) => {
                note.set_text_color(cx, self.error_color);
                note.set_text(cx, &message);
            }
            Ok(()) => {
                note.set_text_color(cx, self.normal_color);
                note.set_text(cx, match self.preset {
                    5 => "Click to choose the Julia constant   ·   Scroll to zoom",
                    _ => "Drag to pan   ·   Scroll to zoom   ·   Edit the formula to recompile",
                });
            }
        }
        self.view.redraw(cx);
        result
    }

    fn select(&mut self, cx: &mut Cx, index: usize) {
        self.preset = index;
        self.kind = PRESETS[index].1;
        self.center = Vec2d::default();
        self.scale = 4.;
        let src = PRESETS[index].2;
        self.drop_down(cx, ids!(shader_pick)).set_selected_item(cx, index);
        self.drop_down(cx, ids!(shader_kind)).set_selected_item(cx, self.kind as usize);
        self.text_input(cx, ids!(shader_src)).set_text(cx, src);
        self.params.set(cx, &self.view, if index == 5 { [-0.8,0.156,1.,1.,0.] } else { [1.,1.,1.,1.,0.] });
        let _ = self.edit(cx, src);
    }

    fn world(&self, rect: Rect, pos: Vec2d) -> Vec2d {
        self.center + (pos-rect.pos-rect.size*0.5)*dvec2(1.,-1.)*(self.scale/rect.size.y)
    }

    fn zoom(&mut self, rect: Rect, pos: Vec2d, factor: f64) {
        let anchor = self.world(rect, pos);
        self.scale = (self.scale*factor).clamp(0.000001,1e6);
        self.center += anchor - self.world(rect,pos);
    }
}

impl Widget for CalcShader {
    fn handle_event(&mut self, cx: &mut Cx, event: &Event, scope: &mut Scope) {
        self.view.handle_event(cx, event, scope);
        if !self.view.visible || !self.ready { return; }
        if self.params.handle(cx, &self.view, event) {
            let time = cx.seconds_since_app_start();
            if !self.params.playing || time - self.fps_update > 0.25 {
                let text = if self.params.playing { format!("{:.0} fps", self.params.fps) } else { "Paused".into() };
                self.label(cx, ids!(shader_fps)).set_text(cx, &text);
                self.fps_update = time;
            }
            self.view.redraw(cx);
        }
        let area = self.widget(cx, ids!(shader_frame)).area();
        if let Event::Actions(actions) = event {
            if let Some(i) = self.drop_down(cx, ids!(shader_pick)).selected(actions) {
                self.select(cx, i);
            } else if let Some(i) = self.drop_down(cx, ids!(shader_kind)).selected(actions) {
                self.select(cx, [0,2,4,8][i]);
            } else if let Some(i) = self.drop_down(cx, ids!(field_color)).selected(actions) {
                self.field_color = i;
                self.view.redraw(cx);
            } else if let Some(text) = self.text_input(cx, ids!(shader_src)).changed(actions) {
                let _ = self.edit(cx, &text);
            }
            if self.button(cx, ids!(shader_edit)).clicked(actions) {
                self.collapsed = !self.collapsed;
                self.widget(cx, ids!(shader_src)).set_visible(cx, !self.collapsed);
                self.button(cx, ids!(shader_edit)).set_text(cx, if self.collapsed { "Edit" } else { "Hide editor" });
            }
            if self.button(cx, ids!(shader_resolution)).clicked(actions) {
                self.half = if self.half.is_some() { None } else { Some(HalfResolution::new(cx)) };
                self.button(cx, ids!(shader_resolution)).set_text(cx, if self.half.is_some() { "0.5×" } else { "1×" });
                self.view.redraw(cx);
            }
            if self.button(cx, ids!(shader_reset)).clicked(actions) {
                self.center = Vec2d::default();
                self.scale = 4.;
                self.view.redraw(cx);
            }
            for (id, factor) in [(ids!(shader_zoom_in),0.7), (ids!(shader_zoom_out),1.0/0.7)] {
                if self.button(cx, id).clicked(actions) {
                    self.scale = (self.scale*factor).clamp(0.000001,1e6);
                    self.view.redraw(cx);
                }
            }
        }
        if !area.is_valid(cx) { return; }
        let rect = area.rect(cx);
        if rect.size.y <= 0.0 { return; }
        match event.hits(cx, area) {
            Hit::FingerDown(e) => { self.drag = Some(e.abs); }
            Hit::FingerMove(e) => {
                if let Some(last) = self.drag.replace(e.abs) {
                    self.center += self.world(rect,last)-self.world(rect,e.abs);
                }
            }
            Hit::FingerUp(e) => {
                self.drag = None;
                if self.preset == 5 && e.was_tap() {
                    let p = self.world(rect,e.abs);
                    let v = self.params.vars;
                    self.params.set(cx, &self.view, [p.x,p.y,v.c,v.d,v.t]);
                }
            }
            Hit::FingerScroll(e) => self.zoom(rect,e.abs,(e.scroll.y*0.005).exp()),
            Hit::FingerPinch(e) => self.zoom(rect,e.abs,1./e.scale),
            _ => return,
        }
        self.view.redraw(cx);
    }

    fn draw_walk(&mut self, cx: &mut Cx2d, scope: &mut Scope, walk: Walk) -> DrawStep {
        if !self.ready {
            self.setup(cx);
            self.select(cx, 0);
        }
        let step = self.view.draw_walk(cx, scope, walk);
        if step.is_done() {
            let rect = self.widget(cx, ids!(shader_frame)).area().rect(cx);
            if rect.size.y > 0.0 && rect.size.x > 0.0 {
                let v = self.params.vars;
                self.draw.draw_vars.set_uniform(cx, live_id!(time), &[v.t as f32]);
                self.draw.draw_vars.set_uniform(cx, live_id!(params), &[v.a as f32,v.b as f32,v.c as f32,v.d as f32]);
                self.draw.draw_vars.set_uniform(cx, live_id!(camera), &[self.center.x as f32,self.center.y as f32,self.scale as f32,self.field_color as f32]);
                if let Some(half) = &mut self.half {
                    half.draw(cx, rect, &mut self.draw, &mut self.blit);
                } else {
                    self.draw.draw_abs(cx, rect);
                }
            }
        }
        step
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presets_compile_and_failed_edits_keep_the_previous_shader() {
        let mut cx = Cx::new(Box::new(|_, _| {}));
        cx.init_cx_os();
        let mut shader = cx.with_vm(|vm| {
            makepad_widgets::script_mod(vm);
            crate::script_mod(vm);
            assert!(vm.take_errors().is_empty());
            for (i, (name, kind, src)) in PRESETS.iter().enumerate() {
                let script = source(src, *kind, i).unwrap();
                check_shader(vm, &script).unwrap_or_else(|e| panic!("{name} {e}"));
            }
            for src in [
                "vec4(asin(x),acos(x),atan(y),atan2(y,x))",
                "vec4(sinh(x),cosh(x),tanh(x),exp(x))",
                "vec4(ln(x),log2(x),log10(x),gamma(x))",
                "vec4(round(x),ceil(x),floor(x),fract(x))",
                "vec4(mod(x,y),x%y,smoothstep(0,1,x),step(x,y))",
                "vec4(x^a,x^-3,cbrt(x),x<y?x:y)",
            ] {
                check_shader(vm, &source(src, Pixel, 0).unwrap()).unwrap_or_else(|e| panic!("{src} {e}"));
            }
            DrawMathShader::script_new_with_default(vm)
        });
        assert!(source("vec4(1,2,3,4)}; mod.bad()", Pixel, 0).is_err());
        let src = source(PRESETS[0].2, Pixel, 0).unwrap();
        apply_shader(&mut cx, &mut shader, &src).unwrap();
        let before = shader.draw_vars.draw_shader_id;
        assert!(apply_shader(&mut cx, &mut shader, "mod.draw.DrawMathShader{pixel: fn(){return self.no_such_method()}}").is_err());
        assert_eq!(before, shader.draw_vars.draw_shader_id);
    }
}
