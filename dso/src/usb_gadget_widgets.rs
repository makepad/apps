#![forbid(unsafe_code)]
use crate::{usb_gadget_panel::Panel, Instrument};
use makepad_widgets::{event::TouchState, *};
use std::collections::BTreeMap;

script_mod! {
    use mod.prelude.widgets_internal.*
    set_type_default() do #(DrawPad::script_shader(vm)){
        ..mod.draw.DrawQuad
        cursor: vec2(0.5,0.5)
        pixel: fn(){
            let grid = abs(fract(self.pos*vec2(12.0,6.0)+vec2(0.5))-vec2(0.5))
            let line = 1.0-smoothstep(0.0,1.3,min(grid.x*self.rect_size.x/12.0,grid.y*self.rect_size.y/6.0))
            let dist = length((self.pos-self.cursor)*self.rect_size)
            return mix(mix(#x102025,#x294047,line),#x79dfbe,1.0-smoothstep(4.0,5.5,dist))
        }
    }
    mod.widgets.UsbGadgetSurface = set_type_default() do #(UsbGadgetSurface::register_widget(vm)){
        draw_text +: {text_style: theme.font_code{font_size: 11}}
    }
    mod.widgets.UsbGadgetHold = set_type_default() do #(UsbGadgetHold::register_widget(vm)){width: Fill height: Fit}
}
/// Holds a key of the keyboard, by its HID usage, or a button of the mouse, by its bit, for as
/// long as the button inside is held.
#[derive(Script, ScriptHook, Widget)]
pub struct UsbGadgetHold {
    #[deref]
    view: View,
    #[live]
    key: u32,
    #[live]
    button: u32,
}
impl Widget for UsbGadgetHold {
    fn handle_event(&mut self, cx: &mut Cx, event: &Event, scope: &mut Scope) {
        let actions = cx.capture_actions(|cx| self.view.handle_event(cx, event, scope));
        for action in actions.iter().filter_map(|action| action.as_widget_action()) {
            let down = match action.cast() {
                ButtonAction::Pressed(_) => true,
                ButtonAction::Clicked(_) | ButtonAction::Released(_) => false,
                _ => continue,
            };
            let Some(p) = Panel::from_cx(cx) else { continue };
            if self.key != 0 { p.hold_key(self.key as u8, down); }
            if self.button != 0 { p.hold_button(self.button as u8, down); }
            cx.get_global::<Instrument>().dirty = true;
        }
        cx.extend_actions(actions);
    }
    fn draw_walk(&mut self, cx: &mut Cx2d, scope: &mut Scope, walk: Walk) -> DrawStep {
        self.view.draw_walk(cx, scope, walk)
    }
}
#[derive(Script, ScriptHook)]
#[repr(C)]
struct DrawPad {
    #[deref]
    draw_super: DrawQuad,
    #[live]
    cursor: Vec2f,
}
#[derive(Script, ScriptHook, Widget)]
pub struct UsbGadgetSurface {
    #[uid]
    uid: WidgetUid,
    #[walk]
    walk: Walk,
    #[area]
    #[rust]
    area: Area,
    #[redraw]
    #[live]
    paint: DrawColor,
    #[live]
    draw_text: DrawText,
    #[live]
    pad: DrawPad,
    #[live]
    trackpad: bool,
    #[rust]
    held: BTreeMap<u64, u8>,
    #[rust]
    generation: u64,
    #[rust]
    pointer: Option<(u64, Vec2d)>,
    #[rust]
    cursor: Option<Vec2d>,
}
const WHITE: [u8; 7] = [0, 2, 4, 5, 7, 9, 11];
const NAMES: [&str; 7] = ["C", "D", "E", "F", "G", "A", "B"];
fn key_rect(r: Rect, i: usize, black: bool) -> Rect {
    let w = r.size.x / 14.;
    let x = i as f64 * w;
    if black {
        Rect {
            pos: r.pos + dvec2(x + w * 0.68, 0.),
            size: dvec2(w * 0.64, r.size.y * 0.61),
        }
    } else {
        Rect {
            pos: r.pos + dvec2(x + 0.5, 0.),
            size: dvec2((w - 1.).max(0.), r.size.y),
        }
    }
}
fn note_for(i: usize, black: bool, oct: u8) -> Option<u8> {
    if black && matches!(i % 7, 2 | 6) {
        return None;
    }
    Some((oct + 1 + i as u8 / 7) * 12 + WHITE[i % 7] + u8::from(black))
}
fn hit_note(r: Rect, at: Vec2d, oct: u8) -> Option<u8> {
    if !r.contains(at) {
        return None;
    }
    for black in [true, false] {
        for i in 0..14 {
            if let Some(n) = note_for(i, black, oct) {
                if key_rect(r, i, black).contains(at) {
                    return Some(n);
                }
            }
        }
    }
    None
}
impl UsbGadgetSurface {
    fn contact(&mut self, cx: &mut Cx, id: u64, at: Vec2d, down: bool) {
        let r = self.area.rect(cx);
        let Some(p) = Panel::from_cx(cx) else { return };
        if self.trackpad {
            if down && self.pointer.is_some_and(|(other, _)| other != id) {
                return;
            }
            if down {
                let target = dvec2(at.x.round(), at.y.round());
                if let Some((_, prev)) = self.pointer {
                    p.motion((target.x - prev.x) as i32, (target.y - prev.y) as i32)
                }
                self.pointer = Some((id, target));
                self.cursor = Some(dvec2(
                    ((at.x - r.pos.x) / r.size.x).clamp(0., 1.),
                    ((at.y - r.pos.y) / r.size.y).clamp(0., 1.),
                ));
            } else if self.pointer.is_some_and(|(who, _)| who == id) {
                self.pointer = None;
            }
        } else {
            let next = if down { hit_note(r, at, p.octave) } else { None };
            if self.held.get(&id).copied() == next {
                return;
            }
            if let Some(old) = self.held.remove(&id) {
                if !self.held.values().any(|&v| v == old) {
                    p.note(old, false)
                }
            }
            if let Some(n) = next {
                if !self.held.values().any(|&v| v == n) {
                    p.note(n, true)
                }
                self.held.insert(id, n);
            }
        }
        cx.get_global::<Instrument>().dirty = true;
        self.area.redraw(cx);
    }
}
impl Widget for UsbGadgetSurface {
    fn handle_event(&mut self, cx: &mut Cx, event: &Event, _: &mut Scope) {
        let Some(p) = Panel::from_cx(cx) else { return };
        if self.generation != p.input_generation {
            self.generation = p.input_generation;
            self.held.clear();
            self.pointer = None;
            self.area.redraw(cx);
        }
        if let Event::TouchUpdate(update) = event {
            let r = self.area.rect(cx);
            for t in &update.touches {
                let id = t.uid;
                let captured = self.held.contains_key(&id) || self.pointer.is_some_and(|(s, _)| s == id);
                match t.state {
                    TouchState::Start if r.contains(t.abs) => self.contact(cx, id, t.abs, true),
                    TouchState::Move if captured => self.contact(cx, id, t.abs, true),
                    TouchState::Stop | TouchState::Cancel if captured => self.contact(cx, id, t.abs, false),
                    _ => {}
                }
            }
            return;
        }
        match event.hits(cx, self.area) {
            Hit::FingerDown(e) if e.is_primary_hit() => self.contact(cx, u64::MAX, e.abs, true),
            Hit::FingerMove(e) => self.contact(cx, u64::MAX, e.abs, true),
            Hit::FingerUp(e) => self.contact(cx, u64::MAX, e.abs, false),
            _ => {}
        }
    }
    fn draw_walk(&mut self, cx: &mut Cx2d, _: &mut Scope, walk: Walk) -> DrawStep {
        let r = cx.walk_turtle_with_area(&mut self.area, walk);
        if self.trackpad {
            let p = self.cursor.unwrap_or(dvec2(0.5, 0.5));
            self.pad.cursor = vec2f(p.x as f32, p.y as f32);
            self.pad.draw_abs(cx, r);
            return DrawStep::done();
        }
        let oct = cx
            .get_global_ref::<Instrument>()
            .map_or(3, |s| s.usb_gadget.octave);
        for black in [false, true] {
            for i in 0..14 {
                let Some(n) = note_for(i, black, oct) else {
                    continue;
                };
                let key = key_rect(r, i, black);
                let pressed = self.held.values().any(|&v| v == n);
                self.paint.color = if pressed {
                    vec4f(0.36, 0.82, 0.66, 1.)
                } else if black {
                    vec4f(0.075, 0.12, 0.14, 1.)
                } else {
                    vec4f(0.86, 0.91, 0.87, 1.)
                };
                self.paint.draw_abs(cx, key);
                let name = format!(
                    "{}{}{}",
                    NAMES[i % 7],
                    if black { "♯" } else { "" },
                    oct + i as u8 / 7
                );
                self.draw_text.text_style.font_size = if black { 8.5 } else { 11.0 };
                self.draw_text.color = if black && !pressed {
                    vec4f(0.77, 0.84, 0.81, 1.)
                } else {
                    vec4f(0.10, 0.19, 0.18, 1.)
                };
                let inset = if black {
                    dvec2(2.5, key.size.y - 16.)
                } else {
                    dvec2(3., key.size.y - 19.)
                };
                self.draw_text.draw_abs(cx, key.pos + inset, &name);
            }
        }
        DrawStep::done()
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn raised_keys_win_in_their_own_bounds() {
        let r = Rect {
            pos: dvec2(0., 0.),
            size: dvec2(560., 200.),
        };
        assert_eq!(hit_note(r, dvec2(40., 10.), 3), Some(49));
        assert_eq!(hit_note(r, dvec2(43., 180.), 3), Some(50));
        assert_eq!(hit_note(r, dvec2(554., 180.), 3), Some(71));
    }
}
