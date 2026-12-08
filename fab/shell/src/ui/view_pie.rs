//! The view pie: Q held over a 3D view (a Plate view, the Product view) opens the views round
//! the pointer, each where the view looks from (Top up, Right right, …), Frame selected low
//! right, Frame all low left; the pointer aims, releasing Q takes the slot aimed at (none:
//! nothing) or a press on a slot takes it, Escape closes it. What it takes acts on its view: opening it makes its
//! view the one the camera commands act on (`ViewportState::camera_pane`).
//!
//! Its owner passes it the events first (`FabViewPie::take_event`): a press while it is open
//! is its alone. Each pill is a button by its name in the semantic tree while the pie is open.

use crate::api::{AppState, PaneId, PresetView, ShellAction};
use crate::ui::stage::StageAction;
use makepad_widgets_core::*;

script_mod! {
    use mod.prelude.fab.*
    use mod.widgets.*

    // A pill of the view pie: lighter border tone as fill with the darker float ground as outline
    // at rest, lighting its outline in the accent color and its ink bright while aimed at (`hot`).
    let PiePill = View{
        width: #(PIE_PILL.x) height: #(PIE_PILL.y)
        align: Align{x: 0.5 y: 0.5}
        show_bg: true
        draw_bg: mod.draw.FabFloatBg{
            hot: instance(0.0)
            radius: uniform(#(PIE_PILL.y * 0.5 - 0.5))
            pixel: fn() {
                let lo = min(self.shadow_offset, vec2(0.0, 0.0)) - vec2(self.shadow_radius, self.shadow_radius)
                let hi = max(self.shadow_offset, vec2(0.0, 0.0)) + vec2(self.shadow_radius, self.shadow_radius)
                let p = self.pos * (self.rect_size + hi - lo) + lo
                let shade = GaussShadow.rounded_box_shadow(self.shadow_offset, self.rect_size + self.shadow_offset, p, self.shadow_radius * 0.5, self.radius)
                let sdf = Sdf2d.viewport(p)
                sdf.clear(self.shadow_color * shade)
                sdf.box(0.5, 0.5, self.rect_size.x - 1.0, self.rect_size.y - 1.0, self.radius)
                sdf.fill_keep(self.border_color)
                sdf.stroke(mix(self.color, fab.color_accent, self.hot), mix(1.0, 1.5, self.hot))
                return sdf.result
            }
        }
        label := mod.widgets.FabLabel{
            text: ""
            draw_text +: {
                hot: instance(0.0)
                get_color: fn() { return mix(fab.color_text, fab.color_text_hover, self.hot) }
            }
        }
    }
    mod.widgets.FabViewPieBase = #(FabViewPie::register_widget(vm))
    mod.widgets.FabViewPie = set_type_default() do mod.widgets.FabViewPieBase{
        // over the whole view (its rect is where Q opens it); nothing of it draws while closed
        width: Fill height: Fill flow: Overlay
        pie_hub := View{
            visible: false
            width: #(PIE_HUB) height: #(PIE_HUB)
            show_bg: true
            // (matching the pills' swapped fill/outline and shadow, round, a dot at the centre)
            draw_bg: mod.draw.FabFloatBg{
                radius: uniform(#(PIE_HUB * 0.5 - 0.5))
                pixel: fn() {
                    let lo = min(self.shadow_offset, vec2(0.0, 0.0)) - vec2(self.shadow_radius, self.shadow_radius)
                    let hi = max(self.shadow_offset, vec2(0.0, 0.0)) + vec2(self.shadow_radius, self.shadow_radius)
                    let p = self.pos * (self.rect_size + hi - lo) + lo
                    let shade = GaussShadow.rounded_box_shadow(self.shadow_offset, self.rect_size + self.shadow_offset, p, self.shadow_radius * 0.5, self.radius)
                    let sdf = Sdf2d.viewport(p)
                    sdf.clear(self.shadow_color * shade)
                    let r = self.rect_size.x * 0.5
                    sdf.circle(r, r, r - 1.0)
                    sdf.fill_keep(self.border_color)
                    sdf.stroke(self.color, 1.0)
                    sdf.circle(r, r, 2.5)
                    sdf.fill(fab.color_text)
                    return sdf.result
                }
            }
        }
        pie0 := PiePill{ visible: false a11y: {role: "button" label: "Top"} label +: { text: "Top" } }
        pie1 := PiePill{ visible: false a11y: {role: "button" label: "Back"} label +: { text: "Back" } }
        pie2 := PiePill{ visible: false a11y: {role: "button" label: "Right"} label +: { text: "Right" } }
        pie3 := PiePill{ visible: false a11y: {role: "button" label: "Frame selected"} label +: { text: "Frame selected" } }
        pie4 := PiePill{ visible: false a11y: {role: "button" label: "Bottom"} label +: { text: "Bottom" } }
        pie5 := PiePill{ visible: false a11y: {role: "button" label: "Frame all"} label +: { text: "Frame all" } }
        pie6 := PiePill{ visible: false a11y: {role: "button" label: "Left"} label +: { text: "Left" } }
        pie7 := PiePill{ visible: false a11y: {role: "button" label: "Front"} label +: { text: "Front" } }
    }
}

/// The view pie's pills (points), the hub's side, how far the pills stand from the centre, and
/// how far the pointer goes from it before a direction counts.
const PIE_PILL: DVec2 = DVec2 { x: 112.0, y: 26.0 };
const PIE_HUB: f64 = 26.0;
const PIE_RADIUS: f64 = 124.0;
const PIE_DEAD: f64 = 16.0;

/// The view pie's slot the pointer points at from `centre`: none in the dead zone, else the
/// nearest of the eight compass directions (0 north, clockwise).
fn pie_hot(centre: DVec2, pointer: DVec2) -> Option<u8> {
    let d = pointer - centre;
    if d.length() < PIE_DEAD {
        return None;
    }
    Some(((d.x.atan2(-d.y) / std::f64::consts::FRAC_PI_4).round() as i32).rem_euclid(8) as u8)
}

/// What the view pie's slot does: the view from where it stands (Top up, Right right, …), Front
/// and Back the upper diagonals, the framings the lower ones.
fn pie_action(slot: u8) -> ShellAction {
    match slot {
        0 => ShellAction::PresetView(PresetView::Top),
        1 => ShellAction::PresetView(PresetView::Back),
        2 => ShellAction::PresetView(PresetView::Right),
        3 => ShellAction::FrameSelected,
        4 => ShellAction::PresetView(PresetView::Bottom),
        5 => ShellAction::FrameAll,
        6 => ShellAction::PresetView(PresetView::Left),
        _ => ShellAction::PresetView(PresetView::Front),
    }
}

static PIE_OPEN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Whether the Q view pie is currently open on any viewport.
pub fn active() -> bool {
    PIE_OPEN.load(std::sync::atomic::Ordering::Relaxed)
}

#[derive(Script, ScriptHook, Widget)]
pub struct FabViewPie {
    #[deref]
    view: View,
    /// The view it acts on (its owner's pane).
    #[rust]
    pub pane: Option<PaneId>,
    /// While Q is held: its centre (window points) and the slot pointed at.
    #[rust]
    pie: Option<(DVec2, Option<u8>)>,
    /// The pointer's last place over the window, where the pie opens.
    #[rust]
    pointer: DVec2,
    /// Whether it showed at its last draw.
    #[rust]
    shown: bool,
}

impl FabViewPie {
    /// The pie's events: whether the event was the pie's alone (a press or Escape while it is
    /// open). Its owner calls this before its own handling; the generic event pass skips it.
    pub fn take_event(&mut self, cx: &mut Cx, event: &Event, state: &mut AppState) -> bool {
        match event {
            Event::MouseMove(e) => {
                self.pointer = e.abs;
                if let Some((centre, hot)) = &mut self.pie {
                    let aimed = pie_hot(*centre, e.abs);
                    if aimed != *hot {
                        *hot = aimed;
                        self.view.redraw(cx);
                    }
                    e.handled.set(self.view.area());
                    return true;
                }
                false
            }
            Event::Scroll(e) if self.pie.is_some() => {
                e.handled_x.set(true);
                e.handled_y.set(true);
                true
            }
            Event::Pinch(_) if self.pie.is_some() => true,
            Event::WindowLostFocus(_) | Event::Pause | Event::Background if self.pie.is_some() => {
                self.pie = None;
                PIE_OPEN.store(false, std::sync::atomic::Ordering::Relaxed);
                self.view.redraw(cx);
                false
            }
            Event::Actions(actions) if actions.iter().any(|a| matches!(a.downcast_ref::<StageAction>(), Some(StageAction::ViewPie))) => {
                let view = self.view.area().rect(cx);
                if self.pie.is_none() && view.contains(self.pointer) {
                    // round the pointer, the ring kept inside the view
                    let reach = dvec2(PIE_RADIUS + PIE_PILL.x * 0.5 + 6.0, PIE_RADIUS + PIE_PILL.y * 0.5 + 6.0);
                    let lo = view.pos + reach;
                    let hi = view.pos + view.size - reach;
                    let centre = dvec2(self.pointer.x.clamp(lo.x, hi.x.max(lo.x)), self.pointer.y.clamp(lo.y, hi.y.max(lo.y)));
                    self.pie = Some((centre, pie_hot(centre, self.pointer)));
                    PIE_OPEN.store(true, std::sync::atomic::Ordering::Relaxed);
                    // what it takes acts on this view
                    if let Some(pane) = self.pane {
                        state.view.pressed_pane = Some(pane);
                    }
                    self.view.redraw(cx);
                }
                false
            }
            Event::KeyUp(ke) if ke.key_code == KeyCode::KeyQ => {
                if let Some((_, hot)) = self.pie.take() {
                    PIE_OPEN.store(false, std::sync::atomic::Ordering::Relaxed);
                    if let Some(slot) = hot {
                        cx.action(pie_action(slot));
                    }
                    self.view.redraw(cx);
                }
                false
            }
            Event::KeyDown(ke) if ke.key_code == KeyCode::Escape && self.pie.is_some() => {
                self.pie = None;
                PIE_OPEN.store(false, std::sync::atomic::Ordering::Relaxed);
                self.view.redraw(cx);
                true
            }
            // a press takes the slot it is on (the dead zone: none), and closes the pie
            Event::MouseDown(e) if self.pie.is_some() => {
                e.handled.set(self.view.area());
                if let Some((centre, _)) = self.pie.take() {
                    PIE_OPEN.store(false, std::sync::atomic::Ordering::Relaxed);
                    if let Some(slot) = pie_hot(centre, e.abs) {
                        cx.action(pie_action(slot));
                    }
                }
                self.view.redraw(cx);
                true
            }
            _ => false,
        }
    }

    /// Its pills round its centre as it draws, the one aimed at lit.
    fn sync(&mut self, cx: &mut Cx) {
        let open = self.pie.is_some();
        let pills = [ids!(pie0), ids!(pie1), ids!(pie2), ids!(pie3), ids!(pie4), ids!(pie5), ids!(pie6), ids!(pie7)];
        if open != self.shown {
            self.shown = open;
            self.view.widget(cx, ids!(pie_hub)).set_visible(cx, open);
            for path in pills {
                self.view.widget(cx, path).set_visible(cx, open);
            }
        }
        let Some((centre, hot)) = self.pie else { return };
        if let Some(mut hub) = self.view.widget(cx, ids!(pie_hub)).borrow_mut::<View>() {
            hub.walk.abs_pos = Some(centre - DVec2::all(PIE_HUB * 0.5));
        }
        for (k, path) in pills.into_iter().enumerate() {
            let angle = k as f64 * std::f64::consts::FRAC_PI_4;
            let at = centre + dvec2(angle.sin(), -angle.cos()) * PIE_RADIUS - PIE_PILL * 0.5;
            let lit = if hot == Some(k as u8) { 1.0 } else { 0.0 };
            let pill = self.view.widget(cx, path);
            if let Some(mut view) = pill.borrow_mut::<View>() {
                view.walk.abs_pos = Some(at);
                view.draw_bg.set_dyn_instance(cx, live_id!(hot), &[lit]);
            }
            if let Some(mut label) = pill.label(cx, ids!(label)).borrow_mut() {
                label.draw_text.set_dyn_instance(cx, live_id!(hot), &[lit]);
            }
        }
    }
}

impl Widget for FabViewPie {
    // (its owner passes it its events: `take_event`)
    fn handle_event(&mut self, _cx: &mut Cx, _event: &Event, _scope: &mut Scope) {}

    fn draw_walk(&mut self, cx: &mut Cx2d, scope: &mut Scope, walk: Walk) -> DrawStep {
        self.sync(cx);
        self.view.draw_walk(cx, scope, walk)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::shell::tests::PartTest;
    use makepad_widgets_core::makepad_platform::event::ScrollEvent;
    use std::cell::Cell;

    fn make_pie() -> PartTest {
        let mut test = PartTest::new(|vm| {
            crate::ui::script_mod_kit(vm);
            script_mod(vm);
            let value = vm.eval(script! {
                use mod.widgets.*
                FabViewPie{}
            });
            WidgetRef::script_from_value(vm, value)
        });
        test.root.borrow_mut::<FabViewPie>().unwrap().pane = Some(PaneId::PLATE_ZERO);
        test.draw();
        test
    }

    #[test]
    fn view_pie_consumes_pointer_and_scroll_while_open_and_emits_front() {
        let mut test = make_pie();
        let rect = test.root.area().rect(&test.cx);
        let centre = rect.pos + rect.size * 0.5;
        let front_pos = centre + dvec2(-80.0, -80.0); // upper-left diagonal -> slot 7 (Front)
        assert_eq!(pie_hot(centre, front_pos), Some(7));

        let open_at = |test: &mut PartTest, at: DVec2| {
            let mut state = test.state.borrow_mut();
            let mut pie = test.root.borrow_mut::<FabViewPie>().unwrap();
            let mv0 = Event::MouseMove(MouseMoveEvent {
                abs: at,
                window_id: WindowId(1, 1),
                modifiers: KeyModifiers::default(),
                time: 0.05,
                handled: Cell::new(Area::Empty),
                lock_delta: DVec2::default(),
            });
            assert!(!pie.take_event(&mut test.cx, &mv0, &mut state));
            let open_ev = Event::Actions(vec![Box::new(StageAction::ViewPie)]);
            pie.take_event(&mut test.cx, &open_ev, &mut state);
            assert!(pie.pie.is_some(), "StageAction::ViewPie opens the pie at pointer");
        };

        // 1. Open pie, move pointer toward Front, verify MouseMove & Scroll are consumed while open,
        //    and releasing Q emits ShellAction::PresetView(PresetView::Front).
        open_at(&mut test, centre);
        {
            let mut state = test.state.borrow_mut();
            let mut pie = test.root.borrow_mut::<FabViewPie>().unwrap();

            let mv = Event::MouseMove(MouseMoveEvent {
                abs: front_pos,
                window_id: WindowId(1, 1),
                modifiers: KeyModifiers::default(),
                time: 0.1,
                handled: Cell::new(Area::Empty),
                lock_delta: DVec2::default(),
            });
            assert!(pie.take_event(&mut test.cx, &mv, &mut state), "MouseMove consumed while pie open");
            assert_eq!(pie.pie.map(|(_, hot)| hot), Some(Some(7)));

            let scroll = Event::Scroll(ScrollEvent {
                window_id: WindowId(1, 1),
                scroll: dvec2(-15.0, 10.0),
                abs: front_pos,
                modifiers: KeyModifiers::default(),
                handled_x: Cell::new(false),
                handled_y: Cell::new(false),
                is_mouse: false,
                phase: makepad_widgets_core::studio::ScrollPhase::Momentum,
                time: 0.11,
            });
            assert!(pie.take_event(&mut test.cx, &scroll, &mut state), "Scroll consumed while pie open");
            if let Event::Scroll(s) = &scroll {
                assert!(s.handled_x.get() && s.handled_y.get());
            }

            let key_up = Event::KeyUp(KeyEvent {
                key_code: KeyCode::KeyQ,
                is_repeat: false,
                modifiers: KeyModifiers::default(),
                time: 0.12,
            });
            let actions = test.cx.capture_actions(|cx| {
                pie.take_event(cx, &key_up, &mut state);
            });
            assert!(pie.pie.is_none(), "pie closed on KeyUp(Q)");
            assert!(
                actions.iter().any(|a| matches!(a.downcast_ref::<ShellAction>(), Some(ShellAction::PresetView(PresetView::Front)))),
                "releasing Q over Front emits PresetView::Front"
            );
        }

        // 2. Clicking Front while pie is open consumes MouseDown, closes pie, and emits PresetView::Front.
        open_at(&mut test, centre);
        {
            let mut state = test.state.borrow_mut();
            let mut pie = test.root.borrow_mut::<FabViewPie>().unwrap();
            let down = Event::MouseDown(MouseDownEvent {
                button: MouseButton::PRIMARY,
                abs: front_pos,
                window_id: WindowId(1, 1),
                modifiers: KeyModifiers::default(),
                handled: Cell::new(Area::Empty),
                time: 0.2,
            });
            let mut consumed = false;
            let actions = test.cx.capture_actions(|cx| {
                consumed = pie.take_event(cx, &down, &mut state);
            });
            assert!(consumed && pie.pie.is_none());
            assert!(
                actions.iter().any(|a| matches!(a.downcast_ref::<ShellAction>(), Some(ShellAction::PresetView(PresetView::Front)))),
                "clicking Front emits PresetView::Front"
            );
        }

        // 3. Losing focus / pausing closes an open pie so it cannot stay stuck.
        open_at(&mut test, centre);
        {
            let mut state = test.state.borrow_mut();
            let mut pie = test.root.borrow_mut::<FabViewPie>().unwrap();
            pie.take_event(&mut test.cx, &Event::Pause, &mut state);
            assert!(pie.pie.is_none());
        }
    }
}
