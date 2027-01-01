//! Every servo's angle and warmth, and how the head and the body lean.
//!
//! DOD budget: one draw for each telemetry shown while the page is open: 3 rectangles and 3 texts per
//! servo, written into one string that is used again.
use crate::stick::{beside, extent};
use makepad_duck_remote_proto::{Telemetry, SERVOS};
use makepad_widgets::*;
use std::fmt::Write;

script_mod! {
    use mod.prelude.widgets.*
    use mod.widgets.*

    mod.widgets.RemoteServos = set_type_default() do #(RemoteServos::register_widget(vm)){
        width: Fill height: Fit
        draw_bar +: {color: #xffffff}
        draw_name +: {color: #xc5d1d4 text_style: theme.font_regular{font_size: 9.5}}
        draw_number +: {color: #xe4f3f4 text_style: theme.font_regular{font_size: 9.5}}
        draw_head +: {color: #x95bcb9 text_style: theme.font_bold{font_size: 9.5}}
    }
}

const ROW: f64 = 22.;
/// Wider than this there are two columns.
const COLUMN: f64 = 380.;
/// The angle at a bar's end, in degrees.
const SPAN: f64 = 120.;

/// Cool, warm and hot, as the servos' makers see it: they switch off at 70 °C.
pub fn heat(celsius: f32) -> Vec4f {
    if celsius >= 62. { vec4(0.95, 0.35, 0.3, 1.) } else if celsius >= 50. { vec4(0.98, 0.76, 0.36, 1.) } else { vec4(0.37, 0.88, 0.78, 1.) }
}

#[derive(Script, ScriptHook, Widget)]
pub struct RemoteServos {
    #[uid] uid: WidgetUid,
    #[source] source: ScriptObjectRef,
    #[walk] walk: Walk,
    #[redraw] #[area] #[rust] area: Area,
    #[live] draw_bar: DrawColor,
    #[live] draw_name: DrawText,
    #[live] draw_number: DrawText,
    #[live] draw_head: DrawText,
    #[rust] names: Vec<String>,
    #[rust] servos: [[f32; 2]; SERVOS],
    #[rust] leans: [Option<[f32; 2]>; 2],
    #[rust] text: String,
}

impl RemoteServos {
    fn bar(&mut self, cx: &mut Cx2d, x: f64, y: f64, wide: f64, high: f64, color: Vec4f) {
        self.draw_bar.color = color;
        self.draw_bar.draw_abs(cx, Rect { pos: dvec2(x, y), size: dvec2(wide, high) });
    }

    /// Writes a number that ends at `far`.
    fn number(&mut self, cx: &mut Cx2d, far: f64, y: f64, value: std::fmt::Arguments) {
        self.text.clear();
        let _ = self.text.write_fmt(value);
        let wide = extent(cx, &self.draw_number, &self.text).x;
        beside(cx, &mut self.draw_number, far - wide, y, &self.text);
    }

    fn servo(&mut self, cx: &mut Cx2d, i: usize, at: Vec2d, wide: f64) {
        let [degrees, celsius] = self.servos[i];
        let y = at.y + ROW * 0.5;
        if let Some(name) = self.names.get(i) { beside(cx, &mut self.draw_name, at.x, y, name); }
        let (numbers, left) = (at.x + wide, at.x + 104.);
        let span = (numbers - 92. - left).max(20.);
        self.bar(cx, left, y - 3., span, 6., vec4(0.075, 0.11, 0.125, 1.));
        let to = (degrees as f64 / SPAN).clamp(-1., 1.) * span * 0.5;
        self.bar(cx, left + span * 0.5 + to.min(0.), y - 3., to.abs().max(1.5), 6., heat(celsius));
        self.bar(cx, left + span * 0.5 - 0.5, y - 5., 1., 10., vec4(0.44, 0.53, 0.55, 1.));
        self.number(cx, numbers - 40., y, format_args!("{degrees:.0}°"));
        if celsius > 0. { self.number(cx, numbers, y, format_args!("{celsius:.0} °C")); } else { self.number(cx, numbers, y, format_args!("–")); }
    }
}

impl Widget for RemoteServos {
    fn handle_event(&mut self, _cx: &mut Cx, _event: &Event, _scope: &mut Scope) {}

    fn draw_walk(&mut self, cx: &mut Cx2d, _scope: &mut Scope, walk: Walk) -> DrawStep {
        let room = cx.peek_walk_turtle(Walk { height: Size::Fixed(ROW), ..walk }).size.x;
        let columns = if room >= 2. * COLUMN { 2 } else { 1 };
        let rows = SERVOS.div_ceil(columns);
        let rect = cx.walk_turtle_with_area(&mut self.area, Walk { height: Size::Fixed((rows + 3) as f64 * ROW), ..walk });
        for (i, name) in ["Head", "Body"].into_iter().enumerate() {
            let y = rect.pos.y + (i as f64 + 0.5) * ROW;
            beside(cx, &mut self.draw_head, rect.pos.x, y, name);
            match self.leans[i] {
                Some([roll, pitch]) => {
                    self.number(cx, rect.pos.x + 150., y, format_args!("Roll {:+.1}°", roll.to_degrees()));
                    self.number(cx, rect.pos.x + 260., y, format_args!("Pitch {:+.1}°", pitch.to_degrees()));
                }
                None => self.number(cx, rect.pos.x + 150., y, format_args!("No IMU")),
            }
        }
        let wide = (room - (columns - 1) as f64 * 20.) / columns as f64;
        for i in 0..SERVOS {
            let at = dvec2((i / rows) as f64 * (wide + 20.), ((i % rows) as f64 + 2.5) * ROW);
            self.servo(cx, i, rect.pos + at, wide);
        }
        DrawStep::done()
    }
}

impl RemoteServosRef {
    pub fn set_names(&self, names: Vec<String>) {
        if let Some(mut servos) = self.borrow_mut() { servos.names = names; }
    }

    pub fn show(&self, cx: &mut Cx, told: &Telemetry) {
        let Some(mut servos) = self.borrow_mut() else { return };
        let leans = [told.head_lean, told.body_lean];
        if (servos.servos, servos.leans) != (told.servos, leans) {
            (servos.servos, servos.leans) = (told.servos, leans);
            servos.area.redraw(cx);
        }
    }
}
