//! The map the duck made, with the duck on it. A tap sends it there.
use crate::stick::centred;
use makepad_duck_remote_proto::Map;
use makepad_widgets::*;

script_mod! {
    use mod.prelude.widgets.*
    use mod.widgets.*

    mod.draw.DrawFloor = mod.std.set_type_default() do #(DrawFloor::script_shader(vm)){
        ..mod.draw.DrawQuad
        image: texture_2d(float)
        pixel: fn(){
            let sdf = Sdf2d.viewport(self.pos * self.rect_size)
            sdf.box(0.0, 0.0, self.rect_size.x, self.rect_size.y, 5.0)
            // A line for every metre.
            let p = self.pos * self.rect_size - vec2(self.zero_x, self.zero_y)
            let metre = max(self.metre, 1.0)
            let grid = max(1.0 - smoothstep(0.0, 1.0, abs(fract(p.x / metre + 0.5) - 0.5) * metre), 1.0 - smoothstep(0.0, 1.0, abs(fract(p.y / metre + 0.5) - 0.5) * metre))
            let ground = mix(vec3(0.043, 0.07, 0.082), vec3(0.13, 0.2, 0.215), grid)
            let at = vec2((self.pos.x * self.rect_size.x - self.left) / self.wide, (self.pos.y * self.rect_size.y - self.top) / self.high)
            let seen = self.image.sample(clamp(at, vec2(0.0), vec2(1.0)))
            let inside = step(0.0, at.x) * step(at.x, 1.0) * step(0.0, at.y) * step(at.y, 1.0)
            sdf.fill(vec4(mix(ground, seen.xyz, seen.w * inside), 1.0))
            return sdf.result
        }
    }

    mod.draw.DrawMark = mod.std.set_type_default() do #(DrawMark::script_shader(vm)){
        ..mod.draw.DrawQuad
        pixel: fn(){
            let half = self.rect_size.x * 0.5
            let p = (self.pos - vec2(0.5)) * self.rect_size
            let far = length(p)
            let edge = vec4(0.03, 0.05, 0.06, 1.0)
            if self.is_goal > 0.5 {
                let ring = 1.0 - smoothstep(1.0, 2.2, abs(far - half * 0.6))
                let dot = 1.0 - smoothstep(2.0, 3.2, far)
                let a = max(ring, dot)
                return vec4(0.98 * a, 0.76 * a, 0.36 * a, a)
            }
            // A disc with a beak: where it looks.
            let s = sin(self.turn)
            let c = cos(self.turn)
            let q = vec2(c * p.x - s * p.y, s * p.x + c * p.y)
            let beak = step(0.0, q.x) * (1.0 - smoothstep(-0.8, 0.8, abs(q.y) - (half * 0.95 - q.x) * 0.55))
            let body = 1.0 - smoothstep(half * 0.5 - 0.7, half * 0.5 + 0.7, far)
            let rim = 1.0 - smoothstep(half * 0.5 + 0.8, half * 0.5 + 2.2, far)
            let face = mix(vec4(0.98, 0.62, 0.2, 1.0) * beak, vec4(1.0, 0.95, 0.75, 1.0), body)
            return mix(edge * max(rim, beak), face, max(body, beak))
        }
    }

    mod.widgets.RemoteFloor = set_type_default() do #(RemoteFloor::register_widget(vm)){
        width: Fill height: 240
        draw_floor: mod.draw.DrawFloor{}
        draw_mark: mod.draw.DrawMark{}
        draw_text +: {color: #x8fa3a8 text_style: theme.font_regular{font_size: 10}}
    }
}

#[derive(Script, ScriptHook)]
#[repr(C)]
pub struct DrawFloor {
    #[deref] draw_super: DrawQuad,
    #[live] zero_x: f32,
    #[live] zero_y: f32,
    #[live] metre: f32,
    #[live] left: f32,
    #[live] top: f32,
    #[live(1.0)] wide: f32,
    #[live(1.0)] high: f32,
}

#[derive(Script, ScriptHook)]
#[repr(C)]
pub struct DrawMark {
    #[deref] draw_super: DrawQuad,
    #[live] turn: f32,
    #[live] is_goal: f32,
}

#[derive(Clone, Copy, Debug, Default)]
pub enum FloorAction { #[default] None, Tapped([f32; 2]) }

/// How the floor lies in the widget: x to the right, y up.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Lie { zero: Vec2d, metre: f64 }

impl Lie {
    /// All of `low` to `high`, in metres, in the middle of `size`.
    fn new(low: [f32; 2], high: [f32; 2], size: Vec2d) -> Self {
        let wide = dvec2((high[0] - low[0]) as f64, (high[1] - low[1]) as f64);
        let metre = ((size.x - 16.) / wide.x.max(1.)).min((size.y - 16.) / wide.y.max(1.)).max(1.);
        let middle = dvec2((high[0] + low[0]) as f64, (high[1] + low[1]) as f64) * 0.5;
        Self { zero: dvec2(size.x * 0.5 - middle.x * metre, size.y * 0.5 + middle.y * metre), metre }
    }

    fn place(&self, [x, y]: [f32; 2]) -> Vec2d { dvec2(self.zero.x + x as f64 * self.metre, self.zero.y - y as f64 * self.metre) }

    fn floor(&self, at: Vec2d) -> [f32; 2] { [((at.x - self.zero.x) / self.metre) as f32, ((self.zero.y - at.y) / self.metre) as f32] }
}

#[derive(Script, ScriptHook, Widget)]
pub struct RemoteFloor {
    #[uid] uid: WidgetUid,
    #[source] source: ScriptObjectRef,
    #[walk] walk: Walk,
    #[redraw] #[live] draw_floor: DrawFloor,
    #[live] draw_mark: DrawMark,
    #[live] draw_text: DrawText,
    #[rust] map: Option<(Texture, [f32; 2], [f32; 2])>,
    #[rust] pose: Option<[f32; 3]>,
    #[rust] goal: Option<[f32; 2]>,
    #[rust] lie: Lie,
}

impl Widget for RemoteFloor {
    fn handle_event(&mut self, cx: &mut Cx, event: &Event, _scope: &mut Scope) {
        match event.hits(cx, self.draw_floor.area()) {
            Hit::FingerHoverIn(_) => cx.set_cursor(MouseCursor::Crosshair),
            Hit::FingerUp(up) if up.is_over && up.was_tap() && self.pose.is_some() => {
                cx.widget_action(self.uid, FloorAction::Tapped(self.lie.floor(up.abs - up.rect.pos)));
            }
            _ => {}
        }
    }

    fn draw_walk(&mut self, cx: &mut Cx2d, _scope: &mut Scope, walk: Walk) -> DrawStep {
        let rect = cx.walk_turtle(walk);
        // Without a map, the two metres around the duck.
        let duck = self.pose.map_or([0.; 2], |[x, y, _]| [x, y]);
        let (mut low, mut high) = self.map.as_ref().map_or((duck.map(|v| v - 1.), duck.map(|v| v + 1.)), |(_, low, size)| (*low, [low[0] + size[0], low[1] + size[1]]));
        for at in self.pose.map(|_| duck).into_iter().chain(self.goal) {
            for i in 0..2 { (low[i], high[i]) = (low[i].min(at[i]), high[i].max(at[i])); }
        }
        self.lie = Lie::new(low, high, rect.size);
        let empty = cx.null_texture();
        let (texture, corner, size) = self.map.as_ref().map_or((&empty, [0.; 2], [0.; 2]), |(texture, corner, size)| (texture, *corner, *size));
        self.draw_floor.draw_vars.set_texture(0, texture);
        let far = self.lie.place([corner[0], corner[1] + size[1]]);
        let floor = &mut self.draw_floor;
        (floor.zero_x, floor.zero_y, floor.metre) = (self.lie.zero.x as f32, self.lie.zero.y as f32, self.lie.metre as f32);
        // A map of no size is beyond the edge.
        (floor.left, floor.top) = if size[0] > 0. { (far.x as f32, far.y as f32) } else { (1e6, 1e6) };
        (floor.wide, floor.high) = ((size[0] as f64 * self.lie.metre).max(1.) as f32, (size[1] as f64 * self.lie.metre).max(1.) as f32);
        floor.draw_abs(cx, rect);
        let goal = self.goal.map(|goal| (self.lie.place(goal), 0., 1.));
        let pose = self.pose.map(|[x, y, turn]| (self.lie.place([x, y]), turn, 0.));
        for (at, turn, is_goal) in goal.into_iter().chain(pose) {
            (self.draw_mark.turn, self.draw_mark.is_goal) = (turn, is_goal);
            self.draw_mark.draw_abs(cx, Rect { pos: rect.pos + at - dvec2(15., 15.), size: dvec2(30., 30.) });
        }
        if self.pose.is_none() {
            centred(cx, &mut self.draw_text, rect.pos.x + rect.size.x * 0.5, rect.pos.y + rect.size.y * 0.5, "The duck does not know where it is yet");
        }
        DrawStep::done()
    }
}

/// BGRA pixels with the far row first, as a picture has it.
fn pixels(map: &Map) -> Vec<u32> {
    map.cells.chunks_exact((map.width as usize).max(1)).rev().flatten().map(|cell| {
        let [r, g, b] = Map::rgb(*cell).map(u32::from);
        if *cell == 0 { 0 } else { 0xff00_0000 | r << 16 | g << 8 | b }
    }).collect()
}

impl RemoteFloorRef {
    pub fn tapped(&self, actions: &Actions) -> Option<[f32; 2]> {
        match actions.find_widget_action(self.widget_uid())?.cast() {
            FloorAction::Tapped(at) => Some(at),
            FloorAction::None => None,
        }
    }

    pub fn set_height(&self, cx: &mut Cx, high: f64) {
        let Some(mut floor) = self.borrow_mut() else { return };
        floor.walk.height = Size::Fixed(high.floor());
        floor.draw_floor.redraw(cx);
    }

    pub fn show(&self, cx: &mut Cx, pose: Option<[f32; 3]>, goal: Option<[f32; 2]>) {
        let Some(mut floor) = self.borrow_mut() else { return };
        if (floor.pose, floor.goal) != (pose, goal) {
            (floor.pose, floor.goal) = (pose, goal);
            floor.draw_floor.redraw(cx);
        }
    }

    pub fn set_map(&self, cx: &mut Cx, map: &Map) {
        let Some(mut floor) = self.borrow_mut() else { return };
        floor.draw_floor.redraw(cx);
        if map.cells.is_empty() { return floor.map = None; }
        let (width, height) = (map.width as usize, map.height as usize);
        let texture = Texture::new_with_format(cx, TextureFormat::VecBGRAu8_32 { width, height, data: Some(pixels(map)), updated: TextureUpdated::Full });
        floor.map = Some((texture, map.origin, map.size()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tap_is_where_the_floor_was_drawn() {
        let lie = Lie::new([-1., -3.], [5., 1.], dvec2(400., 240.));
        for at in [[0., 0.], [-1., 1.], [5., -3.], [2.5, 0.25]] {
            let place = lie.place(at);
            assert!((0. ..=400.).contains(&place.x) && (0. ..=240.).contains(&place.y));
            let back = lie.floor(place);
            assert!((back[0] - at[0]).abs() < 1e-4 && (back[1] - at[1]).abs() < 1e-4);
        }
        assert!(lie.place([0., 1.]).y < lie.place([0., 0.]).y, "y is up");
    }

    #[test]
    fn the_far_row_comes_first() {
        let red = Map::color([255, 0, 0]);
        let map = Map { width: 1, height: 2, origin: [0.; 2], cell: 1., cells: vec![red, 0] };
        assert_eq!(pixels(&map), [0, 0xffff_0000]);
    }
}
