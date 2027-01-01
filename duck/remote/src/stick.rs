//! A thumb stick: it springs back, and each has a finger of its own.
use crate::control::past_dead_zone;
use makepad_widgets::{event::DigitId, *};

script_mod! {
    use mod.prelude.widgets.*
    use mod.widgets.*

    mod.draw.DrawStick = mod.std.set_type_default() do #(DrawStick::script_shader(vm)){
        ..mod.draw.DrawQuad
        pixel: fn(){
            let half = self.rect_size.x * 0.5
            let p = (self.pos - vec2(0.5)) * self.rect_size
            let far = length(p)
            let ring = half - 2.0
            let body = 1.0 - smoothstep(ring - 0.7, ring + 0.7, far)
            let rim = (1.0 - smoothstep(0.6, 1.8, abs(far - ring + 1.5)))
            // Tick marks around the well, longer at the four ways.
            let angle = atan2(p.y, p.x)
            let part = abs(fract(angle / 0.2617994 + 0.5) - 0.5) * 0.2617994 * far
            let way = abs(fract(angle / 1.5707963 + 0.5) - 0.5) * 1.5707963 * far
            let small = (1.0 - smoothstep(0.5, 1.3, part)) * step(ring * 0.90, far) * step(far, ring - 4.0)
            let large = (1.0 - smoothstep(0.8, 1.7, way)) * step(ring * 0.84, far) * step(far, ring - 4.0)
            let axes = (1.0 - smoothstep(0.3, 1.0, min(abs(p.x), abs(p.y)))) * step(far, ring * 0.80)
            let circle = 1.0 - smoothstep(0.3, 1.1, abs(far - ring * 0.5))
            let well = mix(vec3(0.045, 0.072, 0.083), vec3(0.085, 0.125, 0.14), clamp(far / ring, 0.0, 1.0))
            let warm = mix(vec3(0.37, 0.88, 0.78), vec3(0.98, 0.76, 0.36), self.warm)
            let lit = mix(vec3(0.27, 0.36, 0.38), warm, self.held)
            let base = mix(well, lit, max(max(small * 0.55, large), max(axes, circle) * 0.28))
            let edged = mix(base, lit, rim)
            // The knob, and its shadow in the well.
            let knob = half * 0.34
            let at = vec2(self.at_x, self.at_y) * (ring - knob - 3.0)
            let shade = (1.0 - smoothstep(knob * 0.7, knob * 1.35, length(p - at - vec2(0.0, 4.0)))) * 0.55
            let shaded = edged * (1.0 - shade)
            let q = p - at
            let r = length(q)
            let top = 1.0 - smoothstep(knob - 0.7, knob + 0.7, r)
            let dish = mix(vec3(0.25, 0.33, 0.35), vec3(0.14, 0.19, 0.21), clamp(q.y / knob * 0.5 + 0.5, 0.0, 1.0))
            let grip = (1.0 - smoothstep(0.5, 1.5, abs(r - knob * 0.72))) * 0.5
            let knob_rim = 1.0 - smoothstep(0.7, 1.9, abs(r - knob + 1.4))
            let dot = 1.0 - smoothstep(3.0, 4.2, r)
            let cap = mix(mix(dish, lit, max(grip, knob_rim)), warm, dot * (0.45 + 0.55 * self.held))
            let color = mix(shaded, cap, top)
            return vec4(color * body, body) * self.alive
        }
    }

    mod.widgets.RemoteStick = set_type_default() do #(RemoteStick::register_widget(vm)){
        width: Fill height: Fill
        draw_ground +: {color: #x0000}
        draw_stick: mod.draw.DrawStick{}
        draw_title +: {color: #x95bcb9 text_style: theme.font_bold{font_size: 9}}
        draw_value +: {color: #xe4f3f4 text_style: theme.font_regular{font_size: 9.5}}
    }
}

#[derive(Script, ScriptHook)]
#[repr(C)]
pub struct DrawStick {
    #[deref] draw_super: DrawQuad,
    #[live] at_x: f32,
    #[live] at_y: f32,
    #[live] held: f32,
    /// The colour of the camera's stick.
    #[live] warm: f32,
    #[live(1.0)] alive: f32,
}

/// Where the stick went, right and up positive.
#[derive(Clone, Copy, Debug, Default)]
pub enum StickAction { #[default] None, Moved([f32; 2]) }

/// The title above the well and the readout below it.
const LINE: f64 = 20.;
/// How fast the knob springs back, per second.
const SPRING: f64 = 22.;

#[derive(Script, ScriptHook, Widget)]
pub struct RemoteStick {
    #[uid] uid: WidgetUid,
    #[source] source: ScriptObjectRef,
    #[walk] walk: Walk,
    #[redraw] #[live] draw_ground: DrawColor,
    #[live] draw_stick: DrawStick,
    #[live] draw_title: DrawText,
    #[live] draw_value: DrawText,
    #[live] title: String,
    #[rust] value: String,
    /// The well, and the finger that holds the knob.
    #[rust] well: Rect,
    #[rust] finger: Option<DigitId>,
    /// Where the knob is, down positive.
    #[rust] knob: Vec2d,
    #[rust] is_warm: bool,
    #[rust(true)] is_alive: bool,
    #[rust] frame: NextFrame,
    #[rust] last: Option<f64>,
}

impl RemoteStick {
    fn hold(&mut self, cx: &mut Cx, abs: Vec2d, rect: Rect) {
        // The touch's rectangle is the widget as it is on the screen; the well is where it was drawn.
        let center = rect.pos + rect.size * 0.5;
        let travel = (self.well.size.x * 0.5 * 0.66 - 5.).max(1.);
        let away = (abs - center) / travel;
        self.knob = away / away.length().max(1.);
        self.draw_ground.redraw(cx);
        self.tell(cx, past_dead_zone([self.knob.x as f32, -self.knob.y as f32]));
    }

    fn tell(&self, cx: &mut Cx, to: [f32; 2]) { cx.widget_action(self.uid, StickAction::Moved(to)); }

    fn release(&mut self, cx: &mut Cx) {
        if self.finger.take().is_none() { return; }
        self.tell(cx, [0.; 2]);
        self.last = None;
        self.frame = cx.new_next_frame();
        self.draw_ground.redraw(cx);
    }
}

impl Widget for RemoteStick {
    fn handle_event(&mut self, cx: &mut Cx, event: &Event, _scope: &mut Scope) {
        if let Some(now) = self.frame.is_event(event) {
            let passed = now.time - self.last.replace(now.time).unwrap_or(now.time - 1. / 60.);
            if self.finger.is_none() {
                self.knob = self.knob * (-SPRING * passed).exp();
                if self.knob.length() < 0.01 { self.knob = dvec2(0., 0.); } else { self.frame = cx.new_next_frame(); }
                self.draw_ground.redraw(cx);
            }
        }
        match event {
            // No finger is told of once the page is hidden: the duck must not walk on.
            Event::WindowLostFocus(_) | Event::Background | Event::Pause => self.release(cx),
            _ => {}
        }
        match event.hits(cx, self.draw_ground.area()) {
            Hit::FingerDown(down) if self.finger.is_none() && self.is_alive => {
                self.finger = Some(down.digit_id);
                self.hold(cx, down.abs, down.rect);
            }
            Hit::FingerMove(at) if self.finger == Some(at.digit_id) => self.hold(cx, at.abs, at.rect),
            Hit::FingerUp(up) if self.finger == Some(up.digit_id) => self.release(cx),
            Hit::FingerHoverIn(_) => cx.set_cursor(MouseCursor::Grab),
            _ => {}
        }
    }

    fn draw_walk(&mut self, cx: &mut Cx2d, _scope: &mut Scope, walk: Walk) -> DrawStep {
        let rect = cx.walk_turtle(walk);
        self.draw_ground.draw_abs(cx, rect);
        let side = rect.size.x.min(rect.size.y - 2. * LINE).floor();
        self.well = Rect { pos: rect.pos + (rect.size - dvec2(side, side)) * 0.5, size: dvec2(side, side) };
        (self.draw_stick.at_x, self.draw_stick.at_y) = (self.knob.x as f32, self.knob.y as f32);
        self.draw_stick.held = self.finger.is_some() as u8 as f32;
        self.draw_stick.warm = self.is_warm as u8 as f32;
        self.draw_stick.alive = if self.is_alive { 1. } else { 0.45 };
        self.draw_stick.draw_abs(cx, self.well);
        centred(cx, &mut self.draw_title, rect.pos.x + rect.size.x * 0.5, self.well.pos.y - LINE * 0.5 - 1., &self.title);
        centred(cx, &mut self.draw_value, rect.pos.x + rect.size.x * 0.5, self.well.pos.y + side + LINE * 0.5 + 1., &self.value);
        DrawStep::done()
    }
}

/// How wide and high a line of text is.
pub fn extent(cx: &mut Cx, draw: &DrawText, text: &str) -> Vec2d {
    let size = draw.layout(cx, 0., 0., None, false, Align::default(), text).size_in_lpxs;
    dvec2(size.width as f64, size.height as f64)
}

/// Draws one line with its middle at `x`, `y`.
pub fn centred(cx: &mut Cx2d, draw: &mut DrawText, x: f64, y: f64, text: &str) {
    if text.is_empty() { return; }
    let size = extent(cx, draw, text);
    draw.draw_abs(cx, dvec2((x - size.x * 0.5).round(), (y - size.y * 0.5).round()), text);
}

/// Draws one line from `x` on, with its middle at `y`.
pub fn beside(cx: &mut Cx2d, draw: &mut DrawText, x: f64, y: f64, text: &str) {
    let size = extent(cx, draw, text);
    draw.draw_abs(cx, dvec2(x.round(), (y - size.y * 0.5).round()), text);
}

impl RemoteStickRef {
    pub fn moved(&self, actions: &Actions) -> Option<[f32; 2]> {
        match actions.find_widget_action(self.widget_uid())?.cast() {
            StickAction::Moved(to) => Some(to),
            StickAction::None => None,
        }
    }

    /// What the stick does, and what it asks for right now.
    pub fn show(&self, cx: &mut Cx, title: &str, value: &str, is_warm: bool, is_alive: bool) {
        let Some(mut stick) = self.borrow_mut() else { return };
        if !is_alive { stick.release(cx); }
        if (stick.title.as_str(), stick.value.as_str(), stick.is_warm, stick.is_alive) == (title, value, is_warm, is_alive) { return; }
        for (to, from) in [(0, title), (1, value)] {
            let text = if to == 0 { &mut stick.title } else { &mut stick.value };
            text.clear();
            text.push_str(from);
        }
        (stick.is_warm, stick.is_alive) = (is_warm, is_alive);
        stick.draw_ground.redraw(cx);
    }
}
