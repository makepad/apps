//! What shines by itself: the beam out of the duck's eye with the picture at its end, and a model's
//! edges. All of it adds light to what is there and hides nothing.
use super::SlideKind;
use makepad_widgets::*;

script_mod! {
    use mod.prelude.widgets.*
    use mod.math.*
    use mod.shader.*
    use mod.draw
    use mod.geom

    mod.draw.DuckHolo = mod.std.set_type_default() do #(DrawHolo::script_shader(vm)){
        alpha_blend: true
        depth_write: false
        cull_mode: @None
        image: texture_2d(float)
        vertex_pos: vertex_position(vec4f)
        fb0: fragment_output(0, vec4f)
        draw_call: uniform_buffer(draw.DrawCallUniforms)
        draw_pass: uniform_buffer(draw.DrawPassUniforms)
        draw_list: uniform_buffer(draw.DrawListUniforms)
        geom: vertex_buffer(geom.IcoVertex, geom.IcoGeom)
        world: varying(vec3f)
        slot: varying(vec4f)

        vertex: fn() {
            let p = self.model * self.geom.pos
            self.world = p.xyz
            self.slot = self.geom.normal
            self.vertex_pos = self.draw_pass.camera_projection * (self.draw_pass.camera_view * vec4(p.xyz, 1.0))
        }

        // The sides of a triangle, a pixel wide wherever they are.
        wire: fn() -> vec4 {
            let d = self.slot.xyz
            let step = abs(dFdx(d)) + abs(dFdy(d))
            let e = d / max(step, vec3(0.000001))
            let near = min(e.x, min(e.y, e.z))
            let line = (1.0 - smoothstep(0.35, 1.35, near)) * self.color.w
            return vec4(self.color.xyz * line, line * 0.8)
        }

        // The skin of the cone. Seen edge on it fades, so that it looks filled with light.
        cone: fn() -> vec4 {
            let eye = (self.draw_pass.camera_inv * vec4(0.0, 0.0, 0.0, 1.0)).xyz
            let out = normalize((self.model * vec4(0.0, cos(self.slot.y), sin(self.slot.y), 0.0)).xyz)
            let facing = abs(dot(out, normalize(eye - self.world)))
            let far = self.slot.x
            let near = 1.0 - far
            let streak = 0.82 + 0.18 * sin(self.slot.y * 18.0 + self.time * 1.3) * sin(self.slot.y * 7.0 - self.time * 0.7)
            let glow = pow(facing, 1.7) * (0.07 + 0.50 * near * near) * streak * smoothstep(0.0, 0.04, far)
            return vec4(self.color.xyz * (glow * self.color.w), 0.0)
        }

        // A thin ring with dashes that go round inside it.
        ring: fn() -> vec4 {
            let r = length(self.slot.xy)
            let angle = atan2(self.slot.y, self.slot.x)
            let line = 1.0 - smoothstep(0.008, 0.030, abs(r - 0.94))
            let dash = smoothstep(0.10, 0.25, sin(angle * 9.0 + self.time * 1.1)) * (1.0 - smoothstep(0.012, 0.030, abs(r - 0.82)))
            let halo = exp(-abs(r - 0.94) * 16.0) * 0.22 * (1.0 - smoothstep(0.97, 1.0, r))
            return vec4(self.color.xyz * ((line * 0.75 + dash * 0.45 + halo) * self.color.w), 0.0)
        }

        // The picture in the air, 16 by 9: what is on the screen, if that is a picture.
        screen: fn() -> vec4 {
            let q = vec2((1.0 - abs(self.slot.x)) * 1.7778, 1.0 - abs(self.slot.y))
            let edge = min(q.x, q.y)
            let line = smoothstep(0.0, 0.012, edge) * (1.0 - smoothstep(0.022, 0.045, edge))
            let halo = exp(-edge * 7.0) * 0.30
            let scan = 0.5 + 0.5 * sin(self.slot.y * 95.0 + self.time * 3.0)
            let sweep = exp(-abs(fract(self.slot.y * 0.5 - self.time * 0.13) - 0.5) * 14.0)
            let uv = vec2(self.slot.x * 0.5 + 0.5, 0.5 - self.slot.y * 0.5)
            let picture = self.image.sample(uv).xyz * (self.pictured * (0.88 + 0.12 * scan))
            let own = self.color.xyz * (line * 0.9 + halo + 0.05 + 0.05 * scan + 0.10 * sweep)
            return vec4((own + picture) * self.color.w, self.pictured * 0.72 * self.color.w)
        }

        pixel: fn() {
            if self.finish < 0.5 { return self.wire() }
            if self.finish < 1.5 { return self.cone() }
            if self.finish < 2.5 { return self.ring() }
            return self.screen()
        }
        fragment: fn(){ self.fb0 = self.pixel() }
    }
}

#[derive(Script, ScriptHook)]
#[repr(C)]
pub struct DrawHolo {
    #[deref] draw_vars: DrawVars,
    #[live] model: Mat4f,
    #[live] pub color: Vec4f,
    #[live] pub time: f32,
    /// 1 if there is a picture to show in the air.
    #[live] pub pictured: f32,
    /// Which of the shader's four kinds of light it is.
    #[live] finish: f32,
}

#[derive(Clone, Copy)]
pub enum Glow {
    Wire,
    Cone,
    Ring,
    Screen,
}

impl DrawHolo {
    pub fn draw(&mut self, cx: &mut Cx2d, geometry: &Geometry, model: Mat4f, glow: Glow) {
        (self.model, self.finish) = (model, f32::from(glow as u8));
        self.draw_vars.geometry_id = Some(geometry.geometry_id());
        if self.draw_vars.can_instance() {
            let area = cx.add_instance(&mut self.draw_vars);
            self.draw_vars.area = cx.update_area_refs(self.draw_vars.area, area);
        }
    }

    pub fn set_picture(&mut self, picture: Option<&Texture>) {
        self.pictured = f32::from(u8::from(picture.is_some()));
        match picture {
            Some(picture) => self.draw_vars.set_texture(0, picture),
            None => self.draw_vars.empty_texture(0),
        }
    }
}

/// The colour of a kind of slide, everywhere in the app.
pub fn color(kind: SlideKind) -> Vec4f {
    match kind {
        SlideKind::Motion => vec4(0.25, 0.88, 1., 1.),
        SlideKind::Model3d => vec4(1., 0.68, 0.22, 1.),
        SlideKind::Synth => vec4(0.72, 0.44, 1., 1.),
        SlideKind::Web => vec4(0.30, 0.52, 1., 1.),
    }
}

/// A geometry of corners as the shader reads them: a place, and four numbers.
pub fn corners(cx: &mut Cx, vertices: Vec<f32>, indices: Vec<u32>) -> Geometry {
    let geometry = Geometry::new(cx);
    geometry.update(cx, indices, vertices);
    geometry
}

/// A cone with its tip at the origin, open at x = 1, where its radius is 1. Each corner knows how far
/// along and at which angle it is.
pub fn cone(cx: &mut Cx) -> Geometry {
    const SIDES: u32 = 64;
    const STEPS: u32 = 12;
    let (mut vertices, mut indices) = (Vec::new(), Vec::new());
    for step in 0..=STEPS {
        let x = step as f32 / STEPS as f32;
        for side in 0..=SIDES {
            let angle = std::f32::consts::TAU * side as f32 / SIDES as f32;
            vertices.extend_from_slice(&[x, angle.cos() * x, angle.sin() * x, 1., x, angle, 0., 0.]);
            if step < STEPS && side < SIDES {
                let a = step * (SIDES + 1) + side;
                let b = a + SIDES + 1;
                indices.extend([a, b, b + 1, a, b + 1, a + 1]);
            }
        }
    }
    corners(cx, vertices, indices)
}

/// A square across the x axis from -1 to 1. Seen along the axis its first number goes to the right and
/// its second one up.
pub fn square(cx: &mut Cx) -> Geometry {
    let vertices = [(-1f32, -1f32), (1., -1.), (1., 1.), (-1., 1.)].into_iter().flat_map(|(u, v)| [0., -u, v, 1., u, v, 0., 0.]).collect();
    corners(cx, vertices, vec![0, 1, 2, 0, 2, 3])
}

/// How bright the beam is. It comes up and goes down softly, and keeps its colour while it goes.
#[derive(Clone, Copy, Debug, Default)]
pub struct Beam {
    kind: Option<SlideKind>,
    /// The colour it has now; none while there never was a beam.
    pub color: Vec4f,
    pub level: f32,
}

impl Beam {
    pub fn set(&mut self, kind: Option<SlideKind>) {
        self.kind = kind;
    }

    /// Returns whether it is to be seen.
    pub fn advance(&mut self, seconds: f32) -> bool {
        let part = 1. - (-seconds.clamp(0., 0.1) / 0.18).exp();
        if let Some(kind) = self.kind {
            let to = color(kind);
            // Out of the dark it has its colour at once.
            self.color = if self.level < 0.01 { to } else { self.color + (to - self.color) * part };
        }
        self.level += (f32::from(u8::from(self.kind.is_some())) - self.level) * part;
        if self.kind.is_none() && self.level < 0.004 {
            self.level = 0.;
        }
        self.level > 0.
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn apart(a: Vec4f, b: Vec4f) -> f32 {
        (a.x - b.x).hypot(a.y - b.y).hypot(a.z - b.z)
    }

    #[test]
    fn a_beam_comes_changes_its_colour_and_goes_without_the_heap() {
        let mut beam = Beam::default();
        let run = |beam: &mut Beam, kind, frames: usize| {
            beam.set(kind);
            let mut seen = false;
            assert_eq!(crate::test_alloc::measured(|| (0..frames).for_each(|_| seen = beam.advance(1. / 60.))), 0);
            seen
        };
        assert!(!run(&mut beam, None, 5));
        assert!(run(&mut beam, Some(SlideKind::Synth), 1) && beam.level < 0.2 && beam.color == color(SlideKind::Synth));
        assert!(run(&mut beam, Some(SlideKind::Synth), 90) && beam.level > 0.99);
        run(&mut beam, Some(SlideKind::Model3d), 4);
        assert!(beam.level > 0.99 && beam.color != color(SlideKind::Model3d) && beam.color != color(SlideKind::Synth));
        run(&mut beam, Some(SlideKind::Model3d), 120);
        assert!(apart(beam.color, color(SlideKind::Model3d)) < 0.01);
        assert!(run(&mut beam, None, 6) && (0.3..0.8).contains(&beam.level));
        assert!(!run(&mut beam, None, 120) && beam.level == 0.);
    }

    #[test]
    fn every_kind_of_slide_has_a_colour_of_its_own() {
        for (i, a) in SlideKind::ALL.into_iter().enumerate() {
            assert!(SlideKind::ALL[i + 1..].iter().all(|b| apart(color(a), color(*b)) > 0.3), "{a:?}");
        }
    }
}
