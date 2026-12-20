//! Shared chrome and frame-driven controls for the visual labs.
use crate::math_ir::Vars;
use makepad_widgets::*;

script_mod! {
    use mod.prelude.widgets.*
    use mod.widgets.*

    mod.widgets.CalcLabButton = Button{
        width: Fit height: 34 margin: 0 padding: Inset{left: 11 right: 11}
        grab_key_focus: false
        align: Align{x: 0.5 y: 0.5}
        draw_bg +: {border_radius: 12.0 border_size: 0.0 color: theme.color_inset_1}
        draw_text +: {color: theme.color_text text_style: theme.font_regular{font_size: 11.0}}
    }
    mod.widgets.CalcLabLabel = Label{
        width: Fit height: Fit padding: 0
        align: Align{y: 0.5}
        draw_text +: {color: theme.color_text text_style: theme.font_regular{font_size: 11.0}}
    }
    mod.widgets.CalcLabRow = ScrollXView{
        width: Fill height: 38 flow: Right spacing: 6 align: Align{y: 0.5}
    }
    mod.widgets.CalcLabInput = TextInput{
        width: Fill height: 36 margin: 0
        align: Align{y: 0.5}
    }
    let Knob = Slider{width: 136 height: 34 min: -5.0 max: 5.0 default: 1.0 precision: 2}
    mod.widgets.CalcLabParams = mod.widgets.CalcLabRow{
        height: 42
        animate := mod.widgets.CalcLabButton{text: "Play"}
        time_t := Knob{text: "t" min: 0.0 max: 20.0 default: 0.0}
        param_a := Knob{text: "a"}
        param_b := Knob{text: "b"}
        param_c := Knob{text: "c"}
        param_d := Knob{text: "d"}
        animate_which := DropDown{width: 88 height: 34 labels: ["t" "a" "b" "c" "d"]}
        bounce := mod.widgets.CalcLabButton{text: "Loop"}
        lower := mod.widgets.CalcLabInput{width: 64 text: "0"}
        upper := mod.widgets.CalcLabInput{width: 64 text: "20"}
        rewind := mod.widgets.CalcLabButton{text: "Reset t"}
    }
}

pub struct Params {
    pub vars: Vars,
    pub playing: bool,
    pub fps: f64,
    tick: NextFrame,
    last: Option<f64>,
    which: usize,
    bounds: [(f64, f64); 5],
    bounce: bool,
    direction: f64,
}

impl Default for Params {
    fn default() -> Self {
        Self {
            vars: Vars { a: 1., b: 1., c: 1., d: 1., ..Default::default() },
            playing: false, fps: 0., tick: NextFrame::default(), last: None,
            which: 0, bounds: [(0.,20.), (-5.,5.), (-5.,5.), (-5.,5.), (-5.,5.)],
            bounce: false, direction: 1.,
        }
    }
}

impl Params {
    fn sliders() -> [&'static [LiveId]; 5] {
        [ids!(time_t), ids!(param_a), ids!(param_b), ids!(param_c), ids!(param_d)]
    }

    fn component(&mut self, index: usize) -> &mut f64 {
        match index {
            0 => &mut self.vars.t, 1 => &mut self.vars.a, 2 => &mut self.vars.b,
            3 => &mut self.vars.c, _ => &mut self.vars.d,
        }
    }

    pub fn set(&mut self, cx: &mut Cx, view: &View, [a,b,c,d,t]: [f64; 5]) {
        for (i, value) in [t,a,b,c,d].into_iter().enumerate() {
            *self.component(i) = value;
            view.slider(cx, Self::sliders()[i]).set_value(cx, value);
        }
    }

    pub fn pause(&mut self, cx: &mut Cx, view: &View) {
        self.playing = false;
        self.last = None;
        self.fps = 0.;
        view.button(cx, ids!(animate)).set_text(cx, "Play");
    }

    pub fn handle(&mut self, cx: &mut Cx, view: &View, event: &Event) -> bool {
        if let Some(frame) = self.tick.is_event(event).filter(|_| self.playing) {
            let dt = frame.time - self.last.replace(frame.time).unwrap_or(frame.time);
            if dt > 0.0 {
                self.fps = if self.fps == 0. { 1./dt } else { self.fps * 0.9 + 0.1/dt };
                let (lo, hi) = self.bounds[self.which];
                let mut value = *self.component(self.which) + self.direction * dt;
                if value > hi || value < lo {
                    if self.bounce {
                        value = value.clamp(lo, hi);
                        self.direction *= -1.;
                    } else {
                        value = lo + (value-lo).rem_euclid(hi-lo);
                    }
                }
                *self.component(self.which) = value;
                view.slider(cx, Self::sliders()[self.which]).set_value(cx, value);
            }
            self.tick = cx.new_next_frame();
            return true;
        }
        let Event::Actions(actions) = event else { return false };
        if view.button(cx, ids!(animate)).clicked(actions) {
            if self.playing { self.pause(cx, view); }
            else {
                self.playing = true;
                self.tick = cx.new_next_frame();
                view.button(cx, ids!(animate)).set_text(cx, "Pause");
            }
            return true;
        }
        if view.button(cx, ids!(bounce)).clicked(actions) {
            self.bounce = !self.bounce;
            self.direction = 1.;
            view.button(cx, ids!(bounce)).set_text(cx, if self.bounce { "Bounce" } else { "Loop" });
        }
        if view.button(cx, ids!(rewind)).clicked(actions) {
            self.vars.t = 0.;
            view.slider(cx, ids!(time_t)).set_value(cx, 0.);
            return true;
        }
        let low = view.text_input(cx, ids!(lower));
        let high = view.text_input(cx, ids!(upper));
        if let Some(i) = view.drop_down(cx, ids!(animate_which)).selected(actions) {
            self.which = i;
            low.set_text(cx, &self.bounds[i].0.to_string());
            high.set_text(cx, &self.bounds[i].1.to_string());
        }
        if low.changed(actions).is_some() || high.changed(actions).is_some() {
            if let (Ok(lo), Ok(hi)) = (low.text().parse::<f64>(), high.text().parse::<f64>()) {
                if lo < hi && (hi-lo).is_finite() {
                    self.bounds[self.which] = (lo,hi);
                    let mut slider = view.widget(cx, Self::sliders()[self.which]);
                    script_apply_eval!(cx, slider, {min: #(lo) max: #(hi)});
                    let value = self.component(self.which);
                    *value = value.clamp(lo,hi);
                    slider.as_slider().set_value(cx, *value);
                    return true;
                }
            }
        }
        let mut changed = false;
        for (i,id) in Self::sliders().into_iter().enumerate() {
            if let Some(value) = view.slider(cx, id).slided(actions) {
                *self.component(i) = value;
                changed = true;
            }
        }
        changed
    }
}
