//! Words to tap, in as many rows as they need.
//!
//! DOD budget: drawn only when the words or a press change; one rectangle and one text per chip.
use crate::stick::{centred, extent};
use makepad_widgets::*;

script_mod! {
    use mod.prelude.widgets.*
    use mod.widgets.*

    mod.draw.DrawChip = mod.std.set_type_default() do #(DrawChip::script_shader(vm)){
        ..mod.draw.DrawQuad
        pixel: fn(){
            let sdf = Sdf2d.viewport(self.pos * self.rect_size)
            sdf.box(0.5, 0.5, self.rect_size.x - 1.0, self.rect_size.y - 1.0, 5.0)
            let base = mix(vec4(0.165, 0.216, 0.239, 1.0), vec4(0.114, 0.486, 0.455, 1.0), self.lit)
            sdf.fill_keep(mix(base, vec4(0.37, 0.88, 0.78, 1.0), self.pressed * 0.5 + self.hover * 0.1))
            sdf.stroke(mix(vec4(0.27, 0.36, 0.38, 1.0), vec4(0.37, 0.88, 0.78, 1.0), self.lit), 1.0)
            return sdf.result
        }
    }

    mod.widgets.RemoteChips = set_type_default() do #(RemoteChips::register_widget(vm)){
        width: Fill height: Fit
        draw_chip: mod.draw.DrawChip{}
        draw_text +: {color: #xe4f3f4 text_style: theme.font_regular{font_size: 11}}
    }
}

#[derive(Script, ScriptHook)]
#[repr(C)]
pub struct DrawChip {
    #[deref] draw_super: DrawQuad,
    #[live] lit: f32,
    #[live] pressed: f32,
    #[live] hover: f32,
}

#[derive(Clone, Copy, Debug, Default)]
pub enum ChipsAction { #[default] None, Tapped(usize) }

const HIGH: f64 = 36.;
const GAP: f64 = 6.;

#[derive(Script, ScriptHook, Widget)]
pub struct RemoteChips {
    #[uid] uid: WidgetUid,
    #[source] source: ScriptObjectRef,
    #[walk] walk: Walk,
    #[redraw] #[area] #[rust] area: Area,
    #[live] draw_chip: DrawChip,
    #[live] draw_text: DrawText,
    #[live] words: Vec<String>,
    /// Chips of one width, this many in a row; 0 is each as wide as its word.
    #[live] columns: usize,
    #[rust] lit: Vec<bool>,
    /// Where each chip is within the widget.
    #[rust] places: Vec<Rect>,
    #[rust] pressed: Option<usize>,
    #[rust] hover: Option<usize>,
}

/// Lays chips of these widths into rows, and tells how high they are together.
fn wrap(widths: &[f64], room: f64, columns: usize, places: &mut Vec<Rect>) -> f64 {
    places.clear();
    let (mut x, mut y) = (0., 0.);
    let even = (room - GAP * columns.saturating_sub(1) as f64) / columns.max(1) as f64;
    for (i, width) in widths.iter().enumerate() {
        let wide = if columns > 0 { even } else { width.min(room) };
        let is_full = if columns > 0 { i % columns == 0 } else { x + wide > room };
        if i > 0 && is_full { (x, y) = (0., y + HIGH + GAP); }
        places.push(Rect { pos: dvec2(x, y), size: dvec2(wide, HIGH) });
        x += wide + GAP;
    }
    if widths.is_empty() { 0. } else { y + HIGH }
}

impl RemoteChips {
    fn find(&self, at: Vec2d) -> Option<usize> { self.places.iter().position(|place| place.contains(at)) }

    fn set(&mut self, cx: &mut Cx, pressed: Option<usize>, hover: Option<usize>) {
        if (self.pressed, self.hover) != (pressed, hover) {
            (self.pressed, self.hover) = (pressed, hover);
            self.area.redraw(cx);
        }
    }
}

impl Widget for RemoteChips {
    fn handle_event(&mut self, cx: &mut Cx, event: &Event, _scope: &mut Scope) {
        match event.hits(cx, self.area) {
            Hit::FingerDown(down) if down.is_primary_hit() => self.set(cx, self.find(down.abs - self.area.rect(cx).pos), None),
            Hit::FingerUp(up) => {
                let pressed = self.pressed;
                self.set(cx, None, None);
                if let Some(chip) = pressed.filter(|_| up.is_over && self.find(up.abs - self.area.rect(cx).pos) == pressed) {
                    cx.widget_action(self.uid, ChipsAction::Tapped(chip));
                }
            }
            Hit::FingerHoverIn(at) | Hit::FingerHoverOver(at) => {
                let over = self.find(at.abs - self.area.rect(cx).pos);
                cx.set_cursor(if over.is_some() { MouseCursor::Hand } else { MouseCursor::Default });
                self.set(cx, self.pressed, over);
            }
            Hit::FingerHoverOut(_) => self.set(cx, self.pressed, None),
            _ => {}
        }
    }

    fn draw_walk(&mut self, cx: &mut Cx2d, _scope: &mut Scope, walk: Walk) -> DrawStep {
        let room = cx.peek_walk_turtle(Walk { height: Size::Fixed(HIGH), ..walk }).size.x;
        let widths: Vec<f64> = self.words.iter().map(|word| (extent(cx, &self.draw_text, word).x + 26.).ceil()).collect();
        let high = wrap(&widths, room, self.columns, &mut self.places);
        let rect = cx.walk_turtle_with_area(&mut self.area, Walk { height: Size::Fixed(high), ..walk });
        for i in 0..self.places.len() {
            let place = self.places[i];
            self.draw_chip.lit = self.lit.get(i).copied().unwrap_or(false) as u8 as f32;
            self.draw_chip.pressed = (self.pressed == Some(i)) as u8 as f32;
            self.draw_chip.hover = (self.hover == Some(i)) as u8 as f32;
            self.draw_chip.draw_abs(cx, Rect { pos: rect.pos + place.pos, ..place });
        }
        for (place, word) in self.places.iter().zip(&self.words) {
            let middle = rect.pos + place.pos + place.size * 0.5;
            centred(cx, &mut self.draw_text, middle.x, middle.y, word);
        }
        DrawStep::done()
    }
}

impl RemoteChipsRef {
    pub fn tapped(&self, actions: &Actions) -> Option<usize> {
        match actions.find_widget_action(self.widget_uid())?.cast() {
            ChipsAction::Tapped(chip) => Some(chip),
            ChipsAction::None => None,
        }
    }

    pub fn set_words(&self, cx: &mut Cx, words: Vec<String>, lit: Vec<bool>) {
        let Some(mut chips) = self.borrow_mut() else { return };
        if (&chips.words, &chips.lit) == (&words, &lit) { return; }
        if chips.words != words { (chips.pressed, chips.hover) = (None, None); }
        (chips.words, chips.lit) = (words, lit);
        chips.area.redraw(cx);
        // With no words there is no area yet to draw again.
        cx.redraw_all();
    }

    pub fn word(&self, chip: usize) -> Option<String> { self.borrow()?.words.get(chip).cloned() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chips_wrap_within_their_room() {
        let mut places = Vec::new();
        assert_eq!(wrap(&[], 100., 0, &mut places), 0.);
        assert_eq!(wrap(&[60., 30., 500.], 100., 0, &mut places), 2. * HIGH + GAP);
        assert_eq!(places.iter().map(|place| (place.pos.x, place.pos.y, place.size.x)).collect::<Vec<_>>(), [(0., 0., 60.), (66., 0., 30.), (0., HIGH + GAP, 100.)]);
        assert_eq!(wrap(&[1.; 5], 312., 3, &mut places), 2. * HIGH + GAP);
        assert!(places.iter().all(|place| place.size.x == 100. && place.pos.x + place.size.x <= 312.));
    }
}
