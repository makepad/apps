//! What the duck sees, with what a pilot needs over it.
use crate::stick::{beside, centred, extent};
use makepad_widgets::*;

script_mod! {
    use mod.prelude.widgets.*
    use mod.widgets.*

    mod.draw.DrawView = mod.std.set_type_default() do #(DrawView::script_shader(vm)){
        ..mod.draw.DrawQuad
        image: texture_2d(float)
        pixel: fn(){
            let sdf = Sdf2d.viewport(self.pos * self.rect_size)
            sdf.box(0.0, 0.0, self.rect_size.x, self.rect_size.y, 5.0)
            // The picture keeps its shape and fills the room: what is too much is cut evenly.
            let room = self.rect_size.x / max(self.rect_size.y, 1.0)
            let share = vec2(min(room / self.shape, 1.0), min(self.shape / room, 1.0))
            let at = (self.pos - vec2(0.5)) * share + vec2(0.5)
            let seen = self.image.sample(at).xyz
            let grid = max(1.0 - smoothstep(0.0, 1.0, abs(fract(self.pos.x * self.rect_size.x / 32.0) - 0.5) * 32.0), 1.0 - smoothstep(0.0, 1.0, abs(fract(self.pos.y * self.rect_size.y / 32.0) - 0.5) * 32.0))
            let none = mix(vec3(0.043, 0.07, 0.082), vec3(0.09, 0.14, 0.155), grid * 0.6)
            let color = mix(none, mix(seen, vec3(dot(seen, vec3(0.3, 0.59, 0.11))) * 0.45, self.stale), self.has)
            // Darker where the numbers are.
            let dim = 1.0 - 0.5 * smoothstep(0.72, 1.0, self.pos.y) - 0.35 * smoothstep(0.2, 0.0, self.pos.y)
            sdf.fill(vec4(color * dim, 1.0))
            return sdf.result
        }
    }

    // The horizon of the duck's head, with a rung for every ten degrees and an arc of roll.
    mod.draw.DrawHorizon = mod.std.set_type_default() do #(DrawHorizon::script_shader(vm)){
        ..mod.draw.DrawQuad
        pixel: fn(){
            let p = (self.pos - vec2(0.5)) * self.rect_size
            let half = self.rect_size.y * 0.5
            let s = sin(self.roll)
            let c = cos(self.roll)
            let along = c * p.x - s * p.y
            let across = c * p.y + s * p.x
            let degree = half / 32.0
            // A head that looks down, which is positive, sees the horizon higher.
            let level = across + self.pitch * 57.29578 * degree
            let inside = 1.0 - smoothstep(half * 0.72, half * 0.80, length(p))
            let line = (1.0 - smoothstep(0.6, 1.5, abs(level))) * step(half * 0.2, abs(along)) * step(abs(along), half * 0.74)
            let step_ = degree * 10.0
            let near = abs(fract(level / step_ + 0.5) - 0.5) * step_
            let rung = (1.0 - smoothstep(0.4, 1.2, near)) * step(half * 0.2, abs(along)) * step(abs(along), half * 0.34) * step(step_ * 0.5, abs(level)) * step(abs(level), step_ * 2.5)
            // The arc: ticks each ten degrees to thirty, and a mark that rolls with the head.
            let far = length(p)
            let angle = atan2(p.x, -p.y)
            let tick = (1.0 - smoothstep(0.5, 1.4, abs(fract(angle / 0.1745329 + 0.5) - 0.5) * 0.1745329 * far)) * step(half * 0.84, far) * step(far, half * 0.92) * step(abs(angle), 0.56)
            let mark = (1.0 - smoothstep(1.2, 2.4, abs(angle + self.roll) * far)) * step(half * 0.80, far) * step(far, half * 0.97)
            // The bird itself never moves.
            let wings = (1.0 - smoothstep(0.9, 2.0, abs(p.y))) * step(half * 0.08, abs(p.x)) * step(abs(p.x), half * 0.17)
            let dot = 1.0 - smoothstep(1.6, 2.8, far)
            let cool = max(max(line, rung * 0.75) * inside, tick * 0.8)
            let warm = max(max(wings, dot), mark)
            let a = max(cool * 0.85, warm)
            let color = mix(vec3(0.62, 0.95, 0.88), vec3(0.98, 0.76, 0.36), step(cool, warm))
            return vec4(color * a, a)
        }
    }

    mod.widgets.RemoteCamera = set_type_default() do #(RemoteCamera::register_widget(vm)){
        width: Fill height: Fill
        draw_view: mod.draw.DrawView{}
        draw_horizon: mod.draw.DrawHorizon{}
        draw_text +: {color: #xe4f3f4 text_style: theme.font_regular{font_size: 9.5}}
        draw_note +: {color: #xffd28a text_style: theme.font_bold{font_size: 10}}
    }
}

#[derive(Script, ScriptHook)]
#[repr(C)]
pub struct DrawView {
    #[deref] draw_super: DrawQuad,
    /// The picture's width by its height.
    #[live(1.6)] shape: f32,
    #[live] has: f32,
    #[live] stale: f32,
}

#[derive(Script, ScriptHook)]
#[repr(C)]
pub struct DrawHorizon {
    #[deref] draw_super: DrawQuad,
    #[live] roll: f32,
    #[live] pitch: f32,
}

/// The words over the picture: two at its top, two at its bottom, and one that matters in its middle.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Hud {
    pub top: [String; 2],
    pub bottom: [String; 2],
    pub note: String,
    /// Roll and pitch of the head in radians.
    pub lean: Option<[f32; 2]>,
    /// The picture is not of now.
    pub is_stale: bool,
}

#[derive(Script, ScriptHook, Widget)]
pub struct RemoteCamera {
    #[uid] uid: WidgetUid,
    #[source] source: ScriptObjectRef,
    #[walk] walk: Walk,
    #[redraw] #[live] draw_view: DrawView,
    #[live] draw_horizon: DrawHorizon,
    #[live] draw_text: DrawText,
    #[live] draw_note: DrawText,
    #[rust] picture: Option<Texture>,
    #[rust] hud: Hud,
}

impl Widget for RemoteCamera {
    fn handle_event(&mut self, _cx: &mut Cx, _event: &Event, _scope: &mut Scope) {}

    fn draw_walk(&mut self, cx: &mut Cx2d, _scope: &mut Scope, walk: Walk) -> DrawStep {
        let rect = cx.walk_turtle(walk);
        let empty = cx.null_texture();
        self.draw_view.draw_vars.set_texture(0, self.picture.as_ref().unwrap_or(&empty));
        self.draw_view.has = self.picture.is_some() as u8 as f32;
        self.draw_view.stale = self.hud.is_stale as u8 as f32;
        self.draw_view.draw_abs(cx, rect);
        if let Some([roll, pitch]) = self.hud.lean {
            // Square and apart from the lines of numbers.
            let side = (rect.size.y - 44.).min(rect.size.x * 0.7).min(280.);
            if side >= 70. {
                (self.draw_horizon.roll, self.draw_horizon.pitch) = (roll, pitch);
                self.draw_horizon.draw_abs(cx, Rect { pos: rect.pos + (rect.size - dvec2(side, side)) * 0.5, size: dvec2(side, side) });
            }
        }
        for (row, y) in [(&self.hud.top, rect.pos.y + 13.), (&self.hud.bottom, rect.pos.y + rect.size.y - 13.)] {
            let far = rect.pos.x + rect.size.x - 10.;
            let right = extent(cx, &self.draw_text, &row[1]).x;
            beside(cx, &mut self.draw_text, far - right, y, &row[1]);
            // The left one is the longer: it gives way.
            if extent(cx, &self.draw_text, &row[0]).x + right + 30. <= rect.size.x { beside(cx, &mut self.draw_text, rect.pos.x + 10., y, &row[0]); }
        }
        if !self.hud.note.is_empty() {
            let y = if rect.size.y > 120. { rect.pos.y + rect.size.y - 34. } else { rect.pos.y + rect.size.y * 0.5 };
            let fits = extent(cx, &self.draw_note, &self.hud.note).x <= rect.size.x - 16.;
            let text = if fits { &self.hud.note[..] } else { first_words(&self.hud.note, rect.size.x) };
            centred(cx, &mut self.draw_note, rect.pos.x + rect.size.x * 0.5, y, text);
        }
        DrawStep::done()
    }
}

/// As many words as surely fit: the panel shows the whole note.
fn first_words(text: &str, room: f64) -> &str {
    let most = (room / 8.) as usize;
    let end = text.char_indices().nth(most).map_or(text.len(), |(at, _)| at);
    if end == text.len() { return text; }
    text[..end].rfind(' ').map_or(&text[..end], |space| &text[..space])
}

impl RemoteCameraRef {
    pub fn show(&self, cx: &mut Cx, hud: Hud) {
        let Some(mut camera) = self.borrow_mut() else { return };
        if camera.hud != hud {
            camera.hud = hud;
            camera.draw_view.redraw(cx);
        }
    }

    /// Shows a picture of BGRA pixels.
    pub fn set_picture(&self, cx: &mut Cx, width: usize, height: usize, pixels: Vec<u32>) {
        let Some(mut camera) = self.borrow_mut() else { return };
        if width == 0 || height == 0 || pixels.len() < width * height { return; }
        camera.draw_view.shape = width as f32 / height as f32;
        match &camera.picture {
            Some(texture) => texture.set_data_u32(cx, width, height, pixels),
            None => camera.picture = Some(Texture::new_with_format(cx, TextureFormat::VecBGRAu8_32 { width, height, data: Some(pixels), updated: TextureUpdated::Full })),
        }
        camera.draw_view.redraw(cx);
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_long_note_is_cut_between_words() {
        assert_eq!(super::first_words("Hold still, größer", 100.), "Hold still,");
        assert_eq!(super::first_words("Hello you", 400.), "Hello you");
        assert_eq!(super::first_words("Hello", 400.), "Hello");
        assert_eq!(super::first_words("ééééééééééééé", 80.), "éééééééééé");
    }
}
