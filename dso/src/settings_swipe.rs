//! Horizontal page selection in the settings body. Buttons receive genuine
//! presses and vertical motion until this recognizer claims the horizontal drag.
use super::*;
use makepad_widgets::event::DigitId;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum ChannelPage { #[default] Main, Tools, Measurements, Statistics }

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum TriggerPage { #[default] Main, Conditions }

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
pub(super) enum Page { Views, Channel(Channel), Logic, Usb, Trigger, System }

impl Page {
    const ORDER: [Self; 9] = [
        Self::Views, Self::Channel(Channel::Ch1), Self::Channel(Channel::Ch2), Self::Channel(Channel::Ch3),
        Self::Channel(Channel::Ch4), Self::Logic, Self::Usb, Self::Trigger, Self::System,
    ];

    fn neighbor(self, step: i32) -> Self {
        let index = Self::ORDER.iter().position(|&p| p == self).unwrap() as i32;
        Self::ORDER[(index + step).clamp(0, Self::ORDER.len() as i32 - 1) as usize]
    }

    fn name(self) -> &'static str {
        match self {
            Self::Views => "Views",
            Self::Channel(ch) => CHANNEL_NAMES[ch.index()],
            Self::Logic => "LA",
            Self::Usb => "USB",
            Self::Trigger => "Trigger",
            Self::System => "System",
        }
    }
}

const CHANNEL_NAMES: [&str; 4] = ["CH1", "CH2", "CH3", "CH4"];

/// What a tap on a tab, or on the switch in it, does.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum TabTap { Open, Root, Toggle }

impl TabTap {
    /// Only the open tab at its first page switches its input: a tap that lands on another tab's
    /// switch opens that tab, and one that leaves a page below the tab does no more than that.
    pub fn of(open: bool, below: bool) -> Self {
        match (open, below) {
            (false, _) => Self::Open,
            (true, true) => Self::Root,
            (true, false) => Self::Toggle,
        }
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
        self.probe_picker = false;
        self.panel.view(cx, ids!(drawer_settings)).set_scroll_pos(cx, dvec2(0., 0.));
        inst(cx).dirty = true;
    }

    pub(super) fn open_trigger_page(&mut self, cx: &mut Cx, page: TriggerPage) {
        self.trigger_page = page;
        self.panel.view(cx, ids!(trigger_panel)).set_scroll_pos(cx, dvec2(0., 0.));
        edit(cx).trigger_path_open = false;
    }

    pub(super) fn open_system_page(&mut self, cx: &mut Cx, page: display_appearance::Page) {
        self.appearance_page = page;
        self.theme_category = inst(cx).theme.category();
        self.panel.view(cx, ids!(system_panel)).set_scroll_pos(cx, dvec2(0., 0.));
        edit(cx);
    }

    /// The page below the open tab: where back leads and what the page is called.
    pub(super) fn settings_below(&self, s: &Instrument) -> Option<(&'static str, &'static str)> {
        let tab = self.settings_page(s);
        let title = match tab {
            Page::Channel(_) => match self.channel_page {
                ChannelPage::Main => return None,
                ChannelPage::Tools => "View tools",
                ChannelPage::Measurements => "Measurements",
                ChannelPage::Statistics => return Some(("Measurements", "Statistics")),
            },
            Page::Logic if self.settings_bus => "Bus decode",
            Page::Trigger if self.trigger_page == TriggerPage::Conditions => "Trigger conditions",
            Page::System if s.network.open => "Remote",
            Page::System if s.replay.open => "Waveform replay",
            Page::System if s.fra.open => "Frequency response",
            Page::System if s.generator_open => "Generator",
            Page::System => self.appearance_page.title()?,
            _ => return None,
        };
        Some((tab.name(), title))
    }

    /// Goes up one page; whether there was one.
    pub(super) fn settings_back(&mut self, cx: &mut Cx) -> bool {
        let s = inst(cx);
        if self.settings_below(s).is_none() { return false; }
        match self.settings_page(s) {
            Page::Channel(_) => self.open_channel_page(cx, if self.channel_page == ChannelPage::Statistics {
                ChannelPage::Measurements
            } else { ChannelPage::Main }),
            Page::Logic => self.leave_bus(cx),
            Page::Trigger => self.open_trigger_page(cx, TriggerPage::Main),
            Page::System if s.network.open => s.network_menu(false),
            Page::System if s.replay.open => s.set_replay_menu(false),
            Page::System if s.fra.open => s.set_fra_menu(false),
            Page::System if s.generator_open => s.set_generator_menu(false),
            Page::System => self.open_system_page(cx, display_appearance::Page::System),
            Page::Views | Page::Usb => {}
        }
        true
    }

    fn leave_bus(&mut self, cx: &mut Cx) {
        self.settings_bus = false;
        self.bus_keypad_open = false;
        self.bus_config_open = false;
        self.panel.view(cx, ids!(logic_settings)).set_scroll_pos(cx, dvec2(0., 0.));
        edit(cx);
    }

    /// A tap on a tab that has an input switch; whether to switch the input over.
    pub(super) fn tap_input_tab(&mut self, cx: &mut Cx, page: Page) -> bool {
        let s = inst(cx);
        let tap = TabTap::of(self.settings_page(s) == page, self.settings_below(s).is_some());
        if tap != TabTap::Toggle { self.select_settings_page(cx, page); }
        tap == TabTap::Toggle
    }

    fn overflow_page(&self, cx: &mut Cx) -> Option<(ViewRef, ScrollPages)> {
        let id = self.scroll_body(inst(cx))?;
        if id == ids!(audio_help) || id == ids!(fixture_body) || !self.has_settings_modal { return None; }
        let view = self.panel.view(cx, id);
        let ext = view.scroll_extent()?;
        Some((view, ScrollPages::new(ext.total.y, ext.visible.y, ext.pos.y)?))
    }

    pub(super) fn sync_settings_overflow(&mut self, cx: &mut Cx) {
        // A phone's page scrolls under the finger and needs its width.
        let state = (self.settings_motion.window_size.x >= 620.).then(|| self.overflow_page(cx)).flatten().map(|(_, p)| (p.position().round() as usize + 1, p.steps + 1,
            p.offset <= 0.5, p.offset >= p.max - 0.5));
        if self.settings_overflow == state { return; }
        self.settings_overflow = state;
        let ui = &mut self.panel.ui(cx);
        ui.show(id!(settings_pager), state.is_some());
        if let Some((index, count, first, last)) = state {
            ui.text(id!(settings_position), format_args!("{index}/{count}"))
                .enable(id!(settings_prev), !first).enable(id!(settings_next), !last);
        }
    }

    pub(super) fn page_settings_scroll(&mut self, cx: &mut Cx, direction: i32) {
        if let Some((view, p)) = self.overflow_page(cx) {
            view.set_scroll_pos(cx, dvec2(0., p.target(direction)));
        }
    }

    pub(super) fn settings_page(&self, s: &Instrument) -> Page {
        if s.trigger_menu { Page::Trigger } else if self.settings_logic { Page::Logic }
        else if self.settings_system { Page::System } else if self.settings_usb { Page::Usb }
        else if self.settings_views { Page::Views } else { Page::Channel(self.settings_channel.unwrap_or(Channel::Ch1)) }
    }

    /// Opens a tab at its first page.
    pub(super) fn select_settings_page(&mut self, cx: &mut Cx, page: Page) {
        if let Page::Channel(ch) = page { self.settings_channel = Some(ch); self.open_channel_page(cx, ChannelPage::Main); }
        if page == Page::Logic && self.settings_bus { self.leave_bus(cx); }
        if page == Page::Trigger { self.open_trigger_page(cx, TriggerPage::Main); }
        self.show_settings_tab(page);
        let s = edit(cx);
        s.set_trigger_menu(page == Page::Trigger);
        if page == Page::System { self.open_system_page(cx, display_appearance::Page::System); }
    }

    /// Marks a tab other than Trigger, which the instrument keeps, as the open one.
    pub(super) fn show_settings_tab(&mut self, page: Page) {
        self.settings_views = page == Page::Views;
        self.settings_logic = page == Page::Logic;
        self.settings_usb = page == Page::Usb;
        self.settings_system = page == Page::System;
    }

    fn page_pointer(&mut self, cx: &mut Cx, digit: DigitId, phase: TouchState, at: Vec2d, time: f64) -> bool {
        let state = inst(cx);
        let page = self.settings_page(state);
        let open = !state.focus && !state.fixture.open && self.has_channel_tabs && self.has_settings_modal;
        let confirming = self.has_reset_confirm && state.confirm_default;
        if phase == TouchState::Start {
            if self.settings_swipe.is_some() || !open { return false; }
            let Some(body_id) = (if confirming { Some(&ids!(reset_confirm)[..]) } else { self.scroll_body(state) }) else { return false; };
            // A finger that slides over the keyboard is still typing.
            if self.wifi_typing(state) { return false; }
            if body_id == ids!(system_panel) && self.appearance_page.on_slider(cx, &self.panel, at) { return false; }
            if page == Page::Views && self.panel.widget(cx, ids!(settings_stage)).area().rect(cx).contains(at) { return false; }
            if body_id == ids!(drawer_settings) && self.channel_page == ChannelPage::Tools {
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
            if back && self.settings_back(cx) { return true; }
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
            Event::MouseDown(e) if e.button.is_primary() => self.page_pointer(cx,id!(mouse).into(),TouchState::Start,e.abs,e.time),
            Event::MouseMove(e) if self.settings_swipe.is_some() => self.page_pointer(cx,id!(mouse).into(),TouchState::Move,e.abs,e.time),
            Event::MouseUp(e) if e.button.is_primary() => self.page_pointer(cx,id!(mouse).into(),TouchState::Stop,e.abs,e.time),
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
    fn only_the_open_tab_at_its_first_page_switches_its_input() {
        assert_eq!(TabTap::of(false, false), TabTap::Open);
        assert_eq!(TabTap::of(false, true), TabTap::Open);
        assert_eq!(TabTap::of(true, true), TabTap::Root);
        assert_eq!(TabTap::of(true, false), TabTap::Toggle);
    }

    #[test]
    fn horizontal_settings_swipes_require_intent_and_never_wrap_or_leave_confirmation() {
        let origin = dvec2(200., 140.);
        let swipe = || PageSwipe::new(id!(mouse).into(),Page::Channel(Channel::Ch1),origin,0.,860.,false);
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
        assert_eq!(Page::Channel(Channel::Ch1).neighbor(-1),Page::Views);
        assert_eq!(Page::Views.neighbor(-1),Page::Views);
    }
}
