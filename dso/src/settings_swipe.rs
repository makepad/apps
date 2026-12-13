//! Horizontal page selection in the settings body. Buttons receive genuine
//! presses and vertical motion until this recognizer claims the horizontal drag.
use super::*;
use makepad_widgets::event::DigitId;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum ChannelPage { #[default] Views, Input, Measurements, Statistics }

#[derive(Clone, Copy, Default, PartialEq, Eq)]
#[repr(u8)]
pub(super) enum TriggerPage { #[default] Main, Families, Conditions }

#[derive(Clone, Copy)]
struct ScrollPages { max: f64, offset: f64, steps: usize }

impl ScrollPages {
    fn new(total: f64, height: f64, offset: f64) -> Option<Self> {
        let max = total - height;
        if height < 1.0 || max <= 1.0 { return None; }
        // Leave a little of the previous screen in view so a row cut by the
        // viewport becomes fully visible on the following screen.
        let steps = (max / (height - 44.0).max(height * 0.75)).ceil() as usize;
        Some(Self { max, offset: offset.clamp(0.0, max), steps })
    }

    fn position(self) -> f64 { self.offset / self.max * self.steps as f64 }
    fn target(self, direction: i32) -> f64 {
        let p = self.position();
        let step = if direction > 0 { (p + 0.0001).floor() + 1.0 } else { (p - 0.0001).ceil() - 1.0 };
        step.clamp(0.0, self.steps as f64) * self.max / self.steps as f64
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Page { Channel(Channel), Logic, Trigger, System }

impl Page {
    const ORDER: [Self; 7] = [
        Self::Channel(Channel::Ch1), Self::Channel(Channel::Ch2), Self::Channel(Channel::Ch3),
        Self::Channel(Channel::Ch4), Self::Logic, Self::Trigger, Self::System,
    ];

    fn neighbor(self, step: i32) -> Self {
        let index = Self::ORDER.iter().position(|&p| p == self).unwrap() as i32;
        Self::ORDER[(index + step).clamp(0, Self::ORDER.len() as i32 - 1) as usize]
    }


}

#[derive(Clone, Copy, PartialEq)]
enum Direction { Pending, Horizontal, Vertical }

pub(super) struct PageSwipe {
    digit: DigitId, page: Page, origin: Vec2d, width: f64, direction: Direction,
    at_leading_edge: bool, previous_x: f64, motion_at: f64, speed: f64, blocked: bool,
}

impl PageSwipe {
    fn new(digit: DigitId, page: Page, at: Vec2d, time: f64, width: f64, blocked: bool) -> Self {
        Self { digit, page, origin: at, width, direction: Direction::Pending,
            at_leading_edge: false, previous_x: at.x, motion_at: time, speed: 0.0, blocked }
    }

    fn observe(&mut self, at: Vec2d, time: f64) {
        let d = at - self.origin;
        if self.direction == Direction::Pending {
            if d.y.abs() >= 9. && d.y.abs() >= d.x.abs() {
                self.direction = Direction::Vertical;
            } else if d.x.abs() >= 12. && d.x.abs() > 1.35 * d.y.abs() {
                self.direction = Direction::Horizontal;
            }
        }
        if (at.x - self.previous_x).abs() >= 1. {
            self.speed = (at.x - self.previous_x) / (time - self.motion_at).max(0.004);
            self.previous_x = at.x;
            self.motion_at = time;
        }
    }

    fn target(&self, at: Vec2d, time: f64) -> Option<Page> {
        if self.blocked || self.direction != Direction::Horizontal { return None; }
        let dx = at.x - self.origin.x;
        let deliberate = dx.abs() >= (self.width * 0.16).clamp(58., 106.);
        let flick = dx.abs() >= 27. && time - self.motion_at <= 0.14 && self.speed * dx.signum() >= 420.;
        (deliberate || flick).then(|| self.page.neighbor(if dx < 0. { 1 } else { -1 }))
    }
}

impl App {
    pub(super) fn open_channel_page(&mut self, cx: &mut Cx, page: ChannelPage) {
        self.channel_page = page;
        self.panel.view(cx, ids!(drawer_settings)).set_scroll_pos(cx, dvec2(0., 0.));
        cx.get_global::<Instrument>().dirty = true;
    }

    pub(super) fn open_trigger_page(&mut self, cx: &mut Cx, page: TriggerPage) {
        self.trigger_page = page;
        self.trigger_secondary_open = false;
        self.window_rails_open = false;
        self.panel.view(cx, ids!(trigger_panel)).set_scroll_pos(cx, dvec2(0., 0.));
        let s = cx.get_global::<Instrument>();
        s.trigger_path_open = false;
        s.dirty = true;
    }

    fn settings_back(&mut self, cx: &mut Cx, page: Page) -> bool {
        if self.theme_palette_open {
            self.theme_palette_open = false;
            cx.get_global::<Instrument>().dirty = true;
            return true;
        }
        match page {
            Page::Channel(_) if self.channel_page != ChannelPage::Views => {
                let parent = if self.channel_page == ChannelPage::Statistics { ChannelPage::Measurements } else { ChannelPage::Views };
                self.open_channel_page(cx, parent);
            }
            Page::Trigger if self.trigger_page != TriggerPage::Main || cx.get_global::<Instrument>().trigger_path_open =>
                self.open_trigger_page(cx, TriggerPage::Main),
            Page::System if self.scroll_body(cx.get_global::<Instrument>()) == Some(ids!(system_panel)) => {
                let Some(parent) = self.appearance_page.parent() else { return false; };
                self.appearance_page = parent;
                self.panel.view(cx, ids!(system_panel)).set_scroll_pos(cx, dvec2(0., 0.));
                cx.get_global::<Instrument>().dirty = true;
            }
            _ => return false,
        }
        true
    }

    fn overflow_page(&self, cx: &mut Cx) -> Option<(ViewRef, ScrollPages)> {
        let id = self.scroll_body(cx.get_global::<Instrument>())?;
        if id == ids!(audio_help) || id == ids!(fixture_body) || !self.has_settings_modal { return None; }
        let view = self.panel.view(cx, id);
        let ext = view.scroll_extent()?;
        Some((view, ScrollPages::new(ext.total.y, ext.visible.y, ext.pos.y)?))
    }

    pub(super) fn sync_settings_overflow(&mut self, cx: &mut Cx) {
        let state = self.overflow_page(cx).map(|(_, p)| (p.position().round() as usize + 1, p.steps + 1,
            p.offset <= 0.5, p.offset >= p.max - 0.5));
        if self.settings_overflow == state { return; }
        self.settings_overflow = state;
        self.panel.widget(cx, ids!(settings_pager)).set_visible(cx, state.is_some());
        if let Some((index, count, first, last)) = state {
            self.panel.label(cx, ids!(settings_position)).set_text(cx, &format!("{index}/{count}"));
            self.panel.button(cx, ids!(settings_prev)).set_disabled(cx, first);
            self.panel.button(cx, ids!(settings_next)).set_disabled(cx, last);
        }
    }

    pub(super) fn page_settings_scroll(&mut self, cx: &mut Cx, direction: i32) {
        if let Some((view, p)) = self.overflow_page(cx) {
            view.set_scroll_pos(cx, dvec2(0., p.target(direction)));
        }
    }

    fn current_settings_page(&self, state: &Instrument) -> Page {
        if state.trigger_menu { Page::Trigger } else if self.settings_logic { Page::Logic }
        else if self.settings_system { Page::System } else { Page::Channel(self.settings_channel.unwrap_or(Channel::Ch1)) }
    }

    fn select_settings_page(&mut self, cx: &mut Cx, page: Page) {
        self.theme_palette_open = false;
        if let Page::Channel(ch) = page { self.settings_channel = Some(ch); self.open_channel_page(cx, ChannelPage::Views); }
        self.settings_logic = page == Page::Logic;
        self.settings_system = page == Page::System;
        let state = cx.get_global::<Instrument>();
        state.set_trigger_menu(page == Page::Trigger);
        state.dirty = true;
    }

    fn page_pointer(&mut self, cx: &mut Cx, digit: DigitId, phase: TouchState, at: Vec2d, time: f64) -> bool {
        let state = cx.get_global::<Instrument>();
        let page = self.current_settings_page(state);
        let open = !state.focus && !state.fixture.open && self.has_channel_tabs && self.has_settings_modal;
        let confirming = self.has_reset_confirm && state.confirm_default;
        if phase == TouchState::Start {
            if self.settings_swipe.is_some() || !open { return false; }
            let Some(body_id) = (if confirming { Some(&ids!(reset_confirm)[..]) } else { self.scroll_body(state) }) else { return false; };
            if body_id == ids!(system_panel) && self.appearance_page.on_slider(cx, &self.panel, at) { return false; }
            if body_id == ids!(drawer_settings) {
                let slider = self.panel.widget(cx, ids!(channel_trace_width));
                if slider.visible() && slider.area().rect(cx).contains(at) { return false; }
            }
            let body = self.panel.widget(cx, body_id).area().rect(cx);
            if body.size.x > 0. && body.size.y > 0. && body.contains(at) {
                let mut swipe = PageSwipe::new(digit,page,at,time,body.size.x,confirming);
                swipe.at_leading_edge = at.x - body.pos.x <= 48.0;
                self.settings_swipe = Some(swipe);
            }
            return false;
        }
        let Some(gesture) = self.settings_swipe.as_mut().filter(|g| g.digit == digit) else { return false; };
        let previous = gesture.direction;
        gesture.blocked |= !open || page != gesture.page || confirming;
        if matches!(phase, TouchState::Move | TouchState::Stop) { gesture.observe(at,time); }
        let horizontal = gesture.direction == Direction::Horizontal;
        if horizontal && previous != Direction::Horizontal {
            // Cancel the initial button/scroll capture before its move or up
            // reaches the widget. Direct key presses and other digits stay live.
            cx.fingers.cancel_digit(digit);
        }
        if matches!(phase, TouchState::Stop | TouchState::Cancel) {
            let target = (phase == TouchState::Stop).then(|| gesture.target(at,time)).flatten();
            let back = target.is_some() && gesture.at_leading_edge && at.x > gesture.origin.x;
            self.settings_swipe = None;
            if back && self.settings_back(cx, page) { return true; }
            if let Some(target) = target.filter(|&p| p != page) { self.select_settings_page(cx,target); }
        }
        horizontal
    }

    pub(super) fn settings_pointer_event(&mut self, cx: &mut Cx, event: &Event) -> bool {
        match event {
            Event::TouchUpdate(ev) => {
                if ev.touches.len() > 1 {
                    if let Some(swipe) = self.settings_swipe.as_mut() { swipe.blocked = true; }
                }
                let mut consumed = false;
                for p in &ev.touches {
                    if p.state == TouchState::Stable || ev.touches.len() > 1 && p.state == TouchState::Start { continue; }
                    consumed |= self.page_pointer(cx, live_id_num!(touch,p.uid).into(), p.state,p.abs,ev.time);
                }
                consumed && ev.touches.len() == 1
            }
            Event::MouseDown(e) if e.button.is_primary() => self.page_pointer(cx,live_id!(mouse).into(),TouchState::Start,e.abs,e.time),
            Event::MouseMove(e) if self.settings_swipe.is_some() => self.page_pointer(cx,live_id!(mouse).into(),TouchState::Move,e.abs,e.time),
            Event::MouseUp(e) if e.button.is_primary() => self.page_pointer(cx,live_id!(mouse).into(),TouchState::Stop,e.abs,e.time),
            Event::WindowLostFocus(_) => { self.settings_swipe = None; false }
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn overflow_navigation_reaches_both_ends_from_a_partial_swipe() {
        assert!(ScrollPages::new(401., 402., 0.).is_none());
        let middle = ScrollPages::new(970., 402., 85.).unwrap();
        assert_eq!(middle.steps, 2);
        assert_eq!(middle.target(-1), 0.);
        assert_eq!(middle.target(1), 284.);
        let second = ScrollPages::new(970., 402., 284.).unwrap();
        assert_eq!(second.target(1), 568.);
        assert_eq!(second.target(-1), 0.);
    }

    #[test]
    fn horizontal_settings_swipes_require_intent_and_never_wrap_or_leave_confirmation() {
        let origin = dvec2(200., 140.);
        let swipe = || PageSwipe::new(live_id!(mouse).into(),Page::Channel(Channel::Ch1),origin,0.,860.,false);
        let mut slow = swipe();
        slow.observe(origin+dvec2(-60.,5.),0.8);
        assert_eq!(slow.target(origin+dvec2(-60.,5.),1.0),None);
        slow.observe(origin+dvec2(-130.,6.),1.8);
        assert_eq!(slow.target(origin+dvec2(-130.,6.),2.0),Some(Page::Channel(Channel::Ch2)));
        let mut fast=swipe();
        fast.observe(origin+dvec2(-35.,3.),0.04);
        assert_eq!(fast.target(origin+dvec2(-35.,3.),0.085),Some(Page::Channel(Channel::Ch2)));
        fast.blocked=true;
        assert_eq!(fast.target(origin+dvec2(-160.,3.),0.09),None);
        let mut vertical=swipe();
        vertical.observe(origin+dvec2(2.,-18.),0.04);
        vertical.observe(origin+dvec2(-140.,-45.),0.13);
        assert_eq!(vertical.target(origin+dvec2(-140.,-45.),0.15),None);
        assert_eq!(Page::System.neighbor(1),Page::System);
        assert_eq!(Page::Channel(Channel::Ch1).neighbor(-1),Page::Channel(Channel::Ch1));
    }
}
