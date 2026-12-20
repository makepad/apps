//! All optical layers are independent of glyph rasterization. In particular
//! none of the effects resample the terminal's text or its background.
use makepad_widgets::*;

script_mod! {
    use mod.prelude.widgets_internal.*
    use mod.widgets.*

    set_type_default() do #(DrawScifiBackdrop::script_shader(vm)) {
        ..mod.draw.DrawQuad
        draw_call_group: @orbital_sky
        pixel: fn() {
            let px = self.pos * self.rect_size
            let pan = self.pointer * 9.0
            let q = (px + pan) / max(self.rect_size.y, 1.0)
            let t = self.phase * 0.11
            let warp = sin(4.1*q.x + sin(3.0*q.y + t)) + 0.45*cos(8.7*q.x - 3.0*q.y - t)
            let ridge = q.y - 0.74 + warp*0.095 + 0.034*sin(16.0*q.y + 9.0*q.x + t)
            let cloud = exp(-abs(ridge)*6.5) * (0.36 + 0.18*warp + 0.16*sin(q.x*13.0 + warp))
            let radial = length(q - vec2(0.86, 1.72))
            let orbit = abs(radial - 1.03) * self.rect_size.y
            let azimuth = abs(fract((q.x - 0.86)/max(0.01,radial)*84.0 + 0.5) - 0.5)
            let scale = (1.0-smoothstep(0.015,0.12,azimuth)) * (1.0-smoothstep(0.0,5.0,orbit))
            let arc = abs(radial - 1.15)*self.rect_size.y
            let grain = sin(q.x*19.0 + 4.0*warp + cos(q.y*13.0 + t))
            let grid = abs(fract((px + pan*0.32)/48.0 + 0.5) - 0.5)*48.0
            let rule = 1.0 - smoothstep(0.0, 0.85, min(grid.x, grid.y))
            let tick = 1.0 - smoothstep(1.0, 3.5, max(grid.x, grid.y))
            let edge = smoothstep(0.08, 0.52, length(self.pos - vec2(0.5)))
            let energy = self.signal.x + self.signal.y*0.55
            let light = mix(self.tint.rgb, self.flare.rgb, self.signal.z)
            let gas = mix(self.dust.rgb, light, clamp(0.42 + ridge + energy*0.2, 0.0, 1.0))
            let wash = gas * max(0.0, cloud) * (0.166 + energy*0.075 + 0.023*grain)
            let rings = 0.058*exp(-orbit*1.6) + scale*0.11 + 0.028*exp(-arc*1.1)
            let lines = rule*(0.012+tick*0.09)*edge + rings*(0.35+edge)
            let rgb = self.base.rgb + self.signal.w*(wash + light*(lines + edge*0.018 + self.signal.z*0.045))
            return vec4(rgb*self.base.a, self.base.a)
        }
    }

    set_type_default() do #(DrawScifiGlow::script_shader(vm)) {
        ..mod.draw.DrawQuad
        draw_call_group: @orbital_glass
        pixel: fn() {
            let p = self.pos * self.rect_size
            let edge = min(p, self.rect_size - p)
            let d = min(edge.x, edge.y)
            var gain = 1.0
            if self.kind < 0.5 {
                // Finite optical spread with a specular core.
                let v = abs(self.pos.y - 0.5)*2.0
                gain = exp(-v*v*4.8)*smoothstep(0.0, 4.0, edge.x)
            } else if self.kind < 1.5 {
                let x = p.x - self.progress*self.rect_size.x
                gain = (0.68*exp(-abs(x)*0.44) + 0.32*exp(-abs(x)*0.026))*exp(-abs(p.y - self.rect_size.y*0.58)*0.38)
            } else if self.kind < 2.5 {
                gain = 0.14 + 0.74*exp(-1.9*d)
            } else if self.kind < 3.5 {
                let segment = fract(p.x/6.0)
                let fill = smoothstep(-0.02, 0.02, self.progress - self.pos.x)
                gain = (0.11 + 0.89*fill) * smoothstep(0.04, 0.22, segment) * (1.0 - smoothstep(0.8, 1.0, segment))
                gain = gain*(0.6 + 0.4*exp(-edge.y))
            }
            let a = gain * self.ink.a
            return vec4(self.ink.rgb*a, a)
        }
    }

    set_type_default() do #(DrawScifiCursorFx::script_shader(vm)) {
        ..mod.draw.DrawQuad
        draw_call_group: @orbital_cursor
        pixel: fn() {
            let p = self.pos*self.rect_size - self.head
            let u = clamp(dot(p, self.tail)/max(dot(self.tail, self.tail), 0.01), 0.0, 1.0)
            let d = length(p - u*self.tail)
            let ribbon = exp(-d*0.27)*(1.0-u)*min(length(self.tail)*0.1, 1.0)
            let q = abs(p) - self.cell*0.5 - vec2(2.0)
            let corner = min(abs(q.x), abs(q.y))
            let mask = step(-3.0, min(q.x,q.y)) * step(max(q.x,q.y), 0.75)
            let reticle = mask*(1.0-smoothstep(0.0, 1.0, corner))
            let bloom = exp(-length(p)*0.12)*(0.55 + self.flash)
            let a = self.ink.a * min(1.0, 0.72*ribbon + bloom + reticle*(0.72 + self.flash))
            return vec4(self.ink.rgb*a, a)
        }
    }

    set_type_default() do #(DrawScifiOverlay::script_shader(vm)) {
        ..mod.draw.DrawQuad
        draw_call_group: @orbital_lens
        pixel: fn() {
            let p = self.pos*self.rect_size
            let edge = min(p, self.rect_size-p)
            let d = min(edge.x,edge.y)
            let corner = (1.0-smoothstep(9.0, 16.0, max(edge.x,edge.y)))*(1.0-smoothstep(0.65, 1.6, d))
            let lens = self.pos-vec2(0.5)
            let aperture = 0.012 + 0.012*sin(p.y*self.pitch*2.0944)
            let shade = (0.15*dot(lens,lens) + aperture*self.scan)*self.ink.a
            var wave = 0.0
            if self.ring < 1.0 {
                let dist = length(p - self.center) - self.ring * min(520.0, length(self.rect_size))
                wave = (exp(-abs(dist)*0.83)*0.44 + exp(-abs(dist)*0.074)*0.13)*(1.0-self.ring)
            }
            let notch = abs(fract(p.y/32.0 + 0.5)-0.5)*32.0
            let ruler = (1.0-smoothstep(0.0,1.1,notch))*(1.0-smoothstep(1.0,5.0,edge.x))
            let border = corner*0.85 + 0.08*exp(-d*0.35) + ruler*0.27
            let a = (wave + border)*self.ink.a
            return vec4(self.ink.rgb*a, min(1.0, a+shade))
        }
    }

    // One instance per interval packs two endpoint pairs. The traces
    // share a phosphor grid and fade towards the oldest sample.
    set_type_default() do #(DrawScifiScope::script_shader(vm)) {
        ..mod.draw.DrawQuad
        draw_call_group: @orbital_scope
        beam: fn(v: vec2) {
            let slope = (v.y - v.x)*self.rect_size.y/max(0.01, self.rect_size.x)
            let d = abs(self.pos.y - mix(v.x,v.y,self.pos.x))*self.rect_size.y/sqrt(1.0 + slope*slope)
            return exp(-d*0.42)*0.33 + (1.0-smoothstep(0.3,1.3,d))*0.67
        }
        pixel: fn() {
            let grid = abs(fract(vec2(self.phase + self.pos.x, self.pos.y*4.0) * vec2(0.125,1.0) + 0.5)-0.5)
            let ticks = 0.12*(1.0-smoothstep(0.0,0.12,min(grid.x*6.0,grid.y)))
            let a = self.beam(self.samples.xy)*self.first.a
            let b = self.beam(self.samples.zw)*self.second.a
            let rgb = self.first.rgb*(a+ticks) + self.second.rgb*b
            return vec4(rgb, min(1.0,a+b+ticks))
        }
    }

    set_type_default() do #(DrawScifiMinimap::script_shader(vm)) {
        ..mod.draw.DrawQuad
        draw_call_group: @orbital_rail
        pixel: fn() {
            let hot = 1.0 - smoothstep(self.density, self.density + 0.12, self.pos.x)
            let beacon = self.beacon*(1.0-smoothstep(0.5, 1.0, self.pos.x))
            let a = self.ink.a * (0.06 + max(hot*0.50, beacon*0.94))
            return vec4(self.ink.rgb*a,a)
        }
    }
}

#[derive(Script, ScriptHook)]
#[repr(C)]
pub struct DrawScifiBackdrop {
    #[deref] draw_super: DrawQuad,
    #[live] pub base: Vec4f,
    #[live] pub tint: Vec4f,
    #[live] pub dust: Vec4f,
    #[live] pub flare: Vec4f,
    #[live] pub signal: Vec4f,
    #[live] pub pointer: Vec2f,
    #[live] pub phase: f32,
}

#[derive(Script, ScriptHook)]
#[repr(C)]
pub struct DrawScifiGlow {
    #[deref] draw_super: DrawQuad,
    #[live] ink: Vec4f,
    #[live] kind: f32,
    #[live] progress: f32,
}

impl DrawScifiGlow {
    pub fn paint(&mut self, cx: &mut Cx2d, rect: Rect, ink: Vec4f, kind: f32, progress: f32) {
        self.ink = ink;
        self.kind = kind;
        self.progress = progress;
        self.draw_abs(cx, rect);
    }
}

#[derive(Script, ScriptHook)]
#[repr(C)]
pub struct DrawScifiCursorFx {
    #[deref] draw_super: DrawQuad,
    #[live] pub ink: Vec4f,
    #[live] pub head: Vec2f,
    #[live] pub tail: Vec2f,
    #[live] pub cell: Vec2f,
    #[live] pub flash: f32,
}

#[derive(Script, ScriptHook)]
#[repr(C)]
pub struct DrawScifiOverlay {
    #[deref] draw_super: DrawQuad,
    #[live] pub ink: Vec4f,
    #[live] pub center: Vec2f,
    #[live] pub pitch: f32,
    #[live] pub ring: f32,
    #[live] pub scan: f32,
}

#[derive(Script, ScriptHook)]
#[repr(C)]
pub struct DrawScifiScope {
    #[deref] draw_super: DrawQuad,
    #[live] pub first: Vec4f,
    #[live] pub second: Vec4f,
    #[live] pub samples: Vec4f,
    #[live] pub phase: f32,
}

#[derive(Script, ScriptHook)]
#[repr(C)]
pub struct DrawScifiMinimap {
    #[deref] draw_super: DrawQuad,
    #[live] pub ink: Vec4f,
    #[live] pub density: f32,
    #[live] pub beacon: f32,
}

#[derive(Default)]
pub(crate) struct Spring {
    pub position: f64,
    pub velocity: f64,
}

impl Spring {
    /// Analytic critically damped step, independent of display refresh rate.
    pub fn advance(&mut self, target: f64, dt: f64, speed: f64) -> bool {
        let delta = self.position - target;
        let v = self.velocity + speed * delta;
        let decay = (-speed * dt).exp();
        self.position = target + (delta + v * dt) * decay;
        self.velocity = (self.velocity - speed * v * dt) * decay;
        if (self.position - target).abs() < 0.002 && self.velocity.abs() < 0.1 {
            self.snap(target);
            return false;
        }
        true
    }

    pub fn snap(&mut self, target: f64) {
        self.position = target;
        self.velocity = 0.0;
    }
}

pub(crate) fn decay(start: Option<f64>, now: f64, duration: f64) -> f32 {
    start.map_or(0.0, |t| (1.0 - (now - t) / duration).clamp(0.0, 1.0) as f32)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cursor_spring_is_frame_rate_independent() {
        let mut a = Spring::default();
        let mut b = Spring::default();
        for _ in 0..6 { a.advance(32.0, 1.0 / 60.0, 48.0); }
        for _ in 0..12 { b.advance(32.0, 1.0 / 120.0, 48.0); }
        assert!((a.position - b.position).abs() < 0.0001);
        assert!(a.position <= 32.0 && !a.advance(32.0, 1.0, 48.0));
    }
}
