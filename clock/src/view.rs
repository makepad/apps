//! The clock surface: the analog face, the alarm book, the stopwatch and
//! the countdown timer, and the DSL for both resident faces — the full
//! clock and the compact home-widget tile the host switches to with
//! `HostedViewMode` over `Event::Custom` (the same message a standalone
//! window and a module's isolate both receive; the `HostedView` child
//! below reads it and swaps faces on its own — nothing here parses it).
//!
//! The full face is one quiet App background with the time typography
//! dominant and one floating navigation capsule; each tab keeps its own
//! page. The alarm editor is a bottom sheet; a ringing alarm or a finished
//! timer is a centred modal panel. The tile is the analog dial by
//! default, a digital face by choice, and whichever activity is live
//! (a ringing alarm, a finished or running timer, a running stopwatch)
//! takes it over while it lasts.
//!
//! Everything the standalone window's `App` used to own — the tick and
//! fast timers, the stopwatch and countdown state, the alarm book and its
//! persistence, the alarm sound — lives on [`ClockView`], so a module
//! host gets the same clock a window does. [`ClockView::ensure_started`]
//! seeds it on the first event or draw, whichever the host gives it
//! first: a window has a `Startup` event, a module instance does not.

use crate::alarm::{self, AlarmBook, Alert, DAILY, WEEKDAYS};
use makepad_civil_time::{local_or_utc, now_secs};
use makepad_strict_json::{self as json, Value};
use crate::alarm_list::{AlarmList, AlarmListAction};
use crate::digits::TabularLabel;
use crate::face::ClockFace;
use crate::laps::LapList;
use crate::local_time::LocalTime;
use crate::ring::TimerRing;
use crate::tabs::{PhoneTabs, PhoneTabsAction};
use crate::wheel::{TimeWheel, WheelAction};
use makepad_widgets::makepad_platform::storage::{StorageHandle, StorageRequestId, StorageResponse, StorageResult};
use makepad_widgets::*;
use std::sync::{atomic::{AtomicBool, Ordering}, Arc};
use std::time::Instant;

/// Elapsed time across start/pause cycles and the completed lap durations.
#[derive(Default)]
pub struct Stopwatch {
    base: f64,
    started: Option<Instant>,
    laps: Vec<f64>,
    last_split: f64,
}

impl Stopwatch {
    pub fn running(&self) -> bool {
        self.started.is_some()
    }
    pub fn elapsed(&self) -> f64 {
        self.base + self.started.map(|s| s.elapsed().as_secs_f64()).unwrap_or(0.0)
    }
    pub fn toggle(&mut self) {
        match self.started.take() {
            Some(s) => self.base += s.elapsed().as_secs_f64(),
            None => self.started = Some(Instant::now()),
        }
    }
    pub fn reset(&mut self) {
        self.base = 0.0;
        self.started = None;
        self.laps.clear();
        self.last_split = 0.0;
    }
    pub fn lap(&mut self) {
        if self.running() {
            self.record(self.elapsed());
        }
    }
    fn record(&mut self, split: f64) {
        self.laps.push(split - self.last_split);
        self.last_split = split;
    }
    pub fn laps(&self) -> &[f64] { &self.laps }
    /// The current lap's running duration, once laps exist.
    pub fn current_lap(&self) -> Option<f64> {
        if self.laps.is_empty() && !self.running() {
            return None;
        }
        Some(self.elapsed() - self.last_split)
    }
}

/// Monotonic countdown. A reset timer stays paused at its preset.
pub struct Countdown {
    /// The duration Reset returns to, in seconds.
    pub preset: f64,
    /// Seconds left at the moment it was last started or paused.
    remaining_at: f64,
    started: Option<Instant>,
    active: bool,
    /// The person's label for this timer.
    pub label: String,
}

impl Default for Countdown {
    fn default() -> Self {
        Self { preset: 300.0, remaining_at: 300.0, started: None, active: false, label: String::new() }
    }
}

impl Countdown {
    pub fn running(&self) -> bool {
        self.started.is_some()
    }
    fn left_at(&self, now: Instant) -> f64 {
        let run = self.started.map(|s| now.saturating_duration_since(s).as_secs_f64()).unwrap_or(0.0);
        (self.remaining_at - run).max(0.0)
    }
    pub fn remaining(&self) -> f64 { self.left_at(Instant::now()) }
    pub fn finished(&self) -> bool { self.active && self.remaining_at == 0.0 }
    pub fn active(&self) -> bool { self.active }

    /// The same sample decides both expiry and pause. Report zero exactly
    /// once, even when the deadline falls on the pause gesture.
    fn settle(&mut self, now: Instant, toggle: bool) -> bool {
        if self.running() {
            let left = self.left_at(now);
            if toggle || left == 0.0 {
                self.remaining_at = left;
                self.started = None;
                return left == 0.0;
            }
        } else if toggle && self.active && !self.finished() {
            self.started = Some(now);
        }
        false
    }
    pub fn start(&mut self, seconds: f64) {
        self.preset = seconds.clamp(0.0, 24.0 * 3600.0);
        self.remaining_at = self.preset;
        self.active = self.preset > 0.0;
        self.started = self.active.then(Instant::now);
    }
    pub fn reset(&mut self) {
        self.started = None;
        self.remaining_at = self.preset;
    }
    pub fn cancel(&mut self) {
        self.reset();
        self.active = false;
    }
    pub fn fraction(&self) -> f64 {
        if self.preset <= 0.0 { 0.0 } else { self.remaining() / self.preset }
    }
}

/// The compact forms the clock declares to a host that parks it (see
/// `Cx::declare_compact_forms`): one row, a landscape tile (see
/// `apply_sizing`) with room for the dial and the time.
pub fn compact_forms() -> Vec<makepad_widgets::makepad_platform::ime::CompactForm> {
    vec![makepad_widgets::makepad_platform::ime::CompactForm::flexible("row", 320.0, 130.0, 100.0)]
}

/// Which face the home tile shows when nothing is live.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum TileFace {
    #[default]
    Analog,
    Digital,
}

impl TileFace {
    fn encode(self) -> Vec<u8> {
        let value = if self == Self::Digital { "digital" } else { "analog" };
        value.as_bytes().to_vec()
    }
}

/// What takes the tile over, in priority order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Activity {
    AlarmRinging,
    TimerDone,
    TimerRunning,
    StopwatchRunning,
    Clock,
}

pub fn activity(alarm_ringing: bool, timer_done: bool, timer_running: bool, stopwatch_running: bool) -> Activity {
    if alarm_ringing {
        Activity::AlarmRinging
    } else if timer_done {
        Activity::TimerDone
    } else if timer_running {
        Activity::TimerRunning
    } else if stopwatch_running {
        Activity::StopwatchRunning
    } else {
        Activity::Clock
    }
}

/// `MM:SS.hh`, or `HH:MM:SS` past an hour (hundredths belong in a
/// trailing box then; the readout drops them).
pub fn stopwatch_text(secs: f64) -> String {
    let hundredths = (secs * 100.0).floor() as u64;
    let (m, s, h) = (hundredths / 6000, (hundredths / 100) % 60, hundredths % 100);
    if m >= 60 {
        format!("{}:{:02}:{:02}", m / 60, m % 60, s)
    } else {
        format!("{:02}:{:02}.{:02}", m, s, h)
    }
}

pub fn hh_mm_ss(secs: f64) -> String {
    let whole = secs.ceil().max(0.0) as u64;
    let (h, m, s) = (whole / 3600, (whole / 60) % 60, whole % 60);
    if h > 0 {
        format!("{}:{:02}:{:02}", h, m, s)
    } else {
        format!("{:02}:{:02}", m, s)
    }
}

/// "Ends 10:24": the wall time a running timer reaches zero.
fn ends_text(now: i64, remaining: f64, zone: fn(i64) -> makepad_civil_time::LocalDateTime) -> String {
    let end = zone(now + remaining.ceil() as i64);
    if end.day_number() != zone(now).day_number() {
        format!("Ends {} {}", makepad_civil_time::WEEKDAY_ABBR[end.weekday() as usize], end.hm())
    } else {
        format!("Ends {}", end.hm())
    }
}

/// One of two side-by-side columns `gap` apart in `page_w`, at most `max`:
/// they always fit, from the 650 pt landscape breakpoint up.
pub fn column_width(page_w: f64, gap: f64, max: f64) -> f64 {
    ((page_w - gap) * 0.5).min(max).max(0.0)
}

const SHEET_OPEN_SECS: f64 = 0.30;
const SHEET_CLOSE_SECS: f64 = 0.22;
const PRESETS: [f64; 3] = [60.0, 300.0, 900.0];

script_mod! {
    use mod.prelude.widgets.*
    use mod.widgets.*

    // Inter 300 for the time readouts: the theme's family with its latin
    // member re-weighted, every fallback member kept.
    let Light = theme.font_regular{
        font_family +: {latin := FontMember{res: crate_resource("makepad_widgets:resources/Inter.ttf") weight: 300.0 asc: 0.0 desc: 0.0}}
    }
    let Text = Label{padding: 0 draw_text +: {color: theme.color_text text_style: theme.font_regular{font_size: 12.75}}}
    let Secondary = Text{draw_text.color: theme.color_text_disabled draw_text.text_style.font_size: 11.25}
    let TextAction = ButtonFlat{
        height: 44 padding: Inset{left: 8 right: 8 top: 0 bottom: 0} margin: 0
        draw_text +: {color: #c86400 color_hover: #c86400 color_down: #a05000 text_style: theme.font_regular{font_size: 12.75}}
        draw_bg +: {pixel: fn(){ return vec4(0.0, 0.0, 0.0, 0.0) }}
    }
    // A round or pill action: Surface with the action colour mixed in.
    let Action = Button{
        width: 80 height: 80 padding: 0 margin: 0 text: "Start"
        draw_text +: {
            color: theme.color_text color_hover: theme.color_text color_down: theme.color_text color_focus: theme.color_text
            text_style: theme.font_bold{font_size: 12.75}
            tone: instance(vec4(0.0, 0.0, 0.0, 0.0))
            get_color: fn() {
                return mix(mix(self.color, self.tone, self.tone.w), self.color_disabled, self.disabled)
            }
        }
        draw_bg +: {
            color: theme.color_inset
            border_size: 0.0
            border_radius: 20.0
            tone: instance(vec4(0.0, 0.0, 0.0, 0.0))
            pixel: fn(){
                let sdf = Sdf2d.viewport(self.pos * self.rect_size)
                sdf.box(0.0, 0.0, self.rect_size.x, self.rect_size.y, self.border_radius)
                let base = mix(self.color, self.tone, self.tone.w * 0.14)
                let pressed = mix(base, self.tone, self.down * 0.12)
                sdf.fill(mix(pressed, mix(self.color, self.color_disabled, 0.5), self.disabled))
                return sdf.result
            }
        }
    }
    // A 48 pt icon target: a 24 pt glyph and a round press wash.
    let IconAction = Button{
        width: 48 height: 48 padding: 0 margin: 0 text: "" spacing: 0 align: Align{x: 0.5 y: 0.5}
        icon_walk: Walk{width: 24 height: 24}
        draw_icon +: {color: theme.color_text}
        draw_bg +: {
            pixel: fn(){
                let sdf = Sdf2d.viewport(self.pos * self.rect_size)
                sdf.circle(self.rect_size.x * 0.5, self.rect_size.y * 0.5, self.rect_size.x * 0.5)
                sdf.fill(vec4(theme.color_text.xyz, 0.08 * self.hover + 0.06 * self.down))
                return sdf.result
            }
        }
    }
    let MenuItem = ButtonFlat{
        width: Fill height: 48 padding: Inset{left: 16 right: 16} margin: 0 align: Align{x: 0.0 y: 0.5}
        draw_text +: {color: theme.color_text color_hover: theme.color_text color_down: theme.color_text text_style: theme.font_regular{font_size: 10.5}}
        draw_bg +: {pixel: fn(){ return Pal.premul(vec4(theme.color_text.xyz, 0.06 * self.hover + 0.06 * self.down)) }}
    }
    let Pill = Action{width: Fill height: 48 draw_bg.border_radius: 12.0}
    let ModalAction = Action{width: Fill height: 56 draw_bg.border_radius: 14.0}
    let SheetRow = View{width: Fill height: 44 flow: Right align: Align{y: 0.5} padding: Inset{left: 20 right: 20} spacing: 12}
    let Hairline = View{width: Fill height: 0.5 show_bg: true draw_bg.color: theme.color_text_disabled margin: Inset{left: 20 right: 20}}

    mod.widgets.ClockViewBase = #(ClockView::register_widget(vm))
    mod.widgets.ClockView = set_type_default() do mod.widgets.ClockViewBase{
        width: Fill height: Fill
        app_view := HostedView{
            full: View{width: Fill height: Fill flow: Overlay
                show_bg: true draw_bg.color: theme.color_bg_app
                // The pages sit above a reserved band for the tab bar (64 pt,
                // 8 pt off the bottom, 8 pt clear above it), so nothing
                // scrolls or rests underneath it.
                content := View{width: Fill height: Fill flow: Down
                    padding: Inset{left: 16 right: 16 top: 0 bottom: 80}
                    // One heading row: the title, and the page's one action
                    // at the trailing edge (the overflow on Clock, Add on
                    // Alarms). The 48 pt targets hang 12 pt past the margin
                    // so their 24 pt glyphs line up with it.
                    head := View{width: Fill height: 56 flow: Right align: Align{y: 0.5} margin: Inset{right: -12}
                        title := Text{text: "Clock" draw_text.text_style: theme.font_bold{font_size: 21}}
                        View{width: Fill height: Fill}
                        alarm_add := IconAction{visible: false icon_walk: Walk{width: 16 height: 16}
                            draw_icon +: {svg: crate_resource("self:resources/icons/plus.svg")}
                        }
                        more_action := IconAction{icon_walk: Walk{width: 18 height: 18}
                            draw_icon +: {svg: crate_resource("self:resources/icons/more.svg")}
                        }
                    }
                    storage_retry := ButtonFlat{visible: false width: Fill height: 44 margin: 0 align: Align{x: 0.5 y: 0.5}}
                    modes := PageFlip{width: Fill height: Fill active_page: @clock_page
                        // Portrait: dial over the readout; landscape: the two
                        // side by side (`apply_sizing` turns the flow).
                        clock_page := ScrollYView{width: Fill height: Fill flow: Down align: Align{x: 0.5}
                            padding: Inset{top: 8 bottom: 16}
                            clock_local := View{width: Fill height: Fit flow: Down align: Align{x: 0.5}
                            face_full := ClockFace{width: 292 height: 292}
                            clock_info := View{width: Fill height: Fit flow: Down align: Align{x: 0.5}
                                time_full := TabularLabel{width: Fill height: 64 margin: Inset{top: 16} draw_text.text_style: Light{font_size: 42}}
                                date_full := Secondary{margin: Inset{top: 8} draw_text.text_style.font_size: 10.5}
                                next_alarm := RoundedView{width: Fill height: 68 margin: Inset{top: 24} flow: Right spacing: 16
                                    padding: Inset{left: 16 right: 16} align: Align{y: 0.5} cursor: MouseCursor.Hand
                                    draw_bg +: {color: theme.color_inset border_radius: 8.0}
                                    Icon{width: 24 height: 24 icon_walk: Walk{width: 24 height: 24}
                                        draw_icon +: {svg: crate_resource("self:resources/icons/bell.svg") color: theme.color_text}}
                                    View{width: Fill height: Fit flow: Down spacing: 2
                                        na_time := Text{width: Fill max_lines: 1 text_overflow: TextOverflow.Ellipsis draw_text.text_style: theme.font_bold{font_size: 12}}
                                        na_repeat := Secondary{width: Fill max_lines: 1 text_overflow: TextOverflow.Ellipsis draw_text.text_style.font_size: 10.5}
                                    }
                                    Icon{width: 20 height: 20 icon_walk: Walk{width: 20 height: 20}
                                        draw_icon +: {svg: crate_resource("self:resources/icons/chevron.svg") color: theme.color_text_disabled}}
                                }
                            }
                            }
                            View{width: Fill height: 56 flow: Right align: Align{y: 0.5} spacing: 12 margin: Inset{top: 16}
                                Text{text: "World Clock" draw_text.text_style: theme.font_bold{font_size: 13}}
                                world_search := TextInput{width: Fill height: 40 empty_text: "Search cities"}
                            }
                            world := WorldList{}
                        }
                        alarm_page := View{width: Fill height: Fill flow: Down
                            alarm_list := AlarmList{width: Fill height: Fill footer: "Sounds while Clock is running."}
                        }
                        stopwatch_page := View{width: Fill height: Fill flow: Down
                            sw_top := View{width: Fill height: Fit flow: Down
                                sw_gap := View{width: Fill height: 56}
                                sw_readout := TabularLabel{width: Fill height: 96 draw_text.text_style: Light{font_size: 57}}
                                sw_buttons := View{width: Fill height: 80 margin: Inset{top: 40} flow: Right padding: Inset{left: 4 right: 4}
                                    sw_left := Action{text: "Lap"}
                                    View{width: Fill height: Fill}
                                    sw_right := Action{text: "Start"}
                                }
                            }
                            laps_wrap := View{width: Fill height: Fill
                                laps := LapList{width: Fill height: Fill margin: Inset{top: 24}}
                            }
                        }
                        timer_page := PageFlip{width: Fill height: Fill active_page: @setup
                            setup := ScrollYView{width: Fill height: Fill flow: Down align: Align{x: 0.5} padding: Inset{bottom: 16}
                                setup_wheel := View{width: Fill height: Fit flow: Down align: Align{x: 0.5} padding: Inset{top: 14}
                                    duration_wheel := DurationWheel{width: Fill height: 220}
                                }
                                setup_form := View{width: Fill height: Fit flow: Down align: Align{x: 0.5}
                                    timer_label := TextInput{width: Fill height: 52 margin: Inset{top: 18} empty_text: "Label"}
                                    presets := View{width: Fill height: 48 margin: Inset{top: 16} flow: Right spacing: 8
                                        preset_1 := Pill{text: "1 min"}
                                        preset_5 := Pill{text: "5 min"}
                                        preset_15 := Pill{text: "15 min"}
                                    }
                                    timer_start := Action{width: 96 height: 64 margin: Inset{top: 32} text: "Start" draw_bg.border_radius: 16.0}
                                }
                            }
                            running := View{width: Fill height: Fill flow: Down align: Align{x: 0.5}
                                ring := TimerRing{width: 308 height: 308 margin: Inset{top: 18}}
                                run_controls := View{width: Fill height: Fit flow: Down align: Align{x: 0.5}
                                    run_buttons := View{width: Fill height: 80 margin: Inset{top: 42} flow: Right padding: Inset{left: 4 right: 4}
                                        timer_cancel := Action{text: "Cancel"}
                                        View{width: Fill height: Fill}
                                        timer_pause := Action{text: "Pause"}
                                    }
                                    timer_reset := TextAction{text: "Reset" visible: false margin: Inset{top: 8}}
                                }
                            }
                        }
                    }
                }
                // The navigation bar: one opaque tonal surface (16 pt corners,
                // one soft shadow) centred 8 pt above the bottom.
                View{width: Fill height: Fill align: Align{x: 0.5 y: 1.0} padding: Inset{bottom: 8}
                    tabs_bar := RoundedShadowView{width: 370 height: 64
                        draw_bg +: {color: theme.color_inset border_radius: 8.0 shadow_color: #0000001f shadow_radius: 8.0 shadow_offset: vec2(0.0, 2.0)}
                        tabs := PhoneTabs{width: Fill height: Fill}
                    }
                }
                // The overflow menu under the heading's trailing action.
                menu_layer := View{visible: false width: Fill height: Fill flow: Overlay
                    menu_scrim := View{width: Fill height: Fill show_bg: true draw_bg.color: #0000 cursor: MouseCursor.Default}
                    View{width: Fill height: Fill align: Align{x: 1.0 y: 0.0} padding: Inset{top: 52 right: 12}
                        menu := RoundedShadowView{width: 224 height: Fit flow: Down padding: Inset{top: 8 bottom: 8}
                            draw_bg +: {color: theme.color_inset border_radius: 6.0 shadow_color: #00000029 shadow_radius: 10.0 shadow_offset: vec2(0.0, 3.0)}
                            tile_face_action := MenuItem{text: "Digital home tile"}
                        }
                    }
                }
                sheet_layer := View{visible: false width: Fill height: Fill flow: Overlay
                    scrim := View{width: Fill height: Fill show_bg: true draw_bg.color: #00000066}
                    View{width: Fill height: Fill align: Align{y: 1.0}
                        sheet := RoundedView{width: Fill height: Fit flow: Down
                            draw_bg +: {color: theme.color_inset border_radius: 14.0}
                            View{width: Fill height: 56 flow: Right align: Align{y: 0.5} padding: Inset{left: 12 right: 12}
                                alarm_cancel := TextAction{text: "Cancel"}
                                View{width: Fill height: Fill align: Align{x: 0.5 y: 0.5}
                                    editor_title := Text{text: "New alarm" draw_text.text_style: theme.font_bold{font_size: 12.75}}
                                }
                                alarm_save := TextAction{text: "Save"}
                            }
                            alarm_wheel := TimeWheel{width: Fill height: 220 margin: Inset{left: 20 right: 20}}
                            SheetRow{margin: Inset{top: 8}
                                Text{text: "Repeat" width: Fill}
                                repeat := DropDown{width: 148 height: 38 margin: 0 align: Align{y: 0.5}
                                    labels: ["Every day" "Once" "Weekdays" "Weekends" "Custom"]
                                }
                            }
                            custom_days := View{visible: false width: Fill height: 44 flow: Right align: Align{y: 0.5} padding: Inset{left: 12 right: 12}
                                mon := ButtonFlat{width: Fill height: 44 margin: 0 padding: 0 text: "M"}
                                tue := ButtonFlat{width: Fill height: 44 margin: 0 padding: 0 text: "T"}
                                wed := ButtonFlat{width: Fill height: 44 margin: 0 padding: 0 text: "W"}
                                thu := ButtonFlat{width: Fill height: 44 margin: 0 padding: 0 text: "T"}
                                fri := ButtonFlat{width: Fill height: 44 margin: 0 padding: 0 text: "F"}
                                sat := ButtonFlat{width: Fill height: 44 margin: 0 padding: 0 text: "S"}
                                sun := ButtonFlat{width: Fill height: 44 margin: 0 padding: 0 text: "S"}
                            }
                            Hairline{}
                            SheetRow{
                                Text{text: "Label"}
                                alarm_label := TextInput{width: Fill height: 44 empty_text: "Alarm"}
                            }
                            Text{text: "While Clock is running · up to 15 min late" draw_text.text_style.font_size: 9.75 margin: Inset{left: 20 top: 12}}
                            View{width: Fill height: 24}
                        }
                    }
                }
                modal := View{visible: false width: Fill height: Fill flow: Overlay
                    View{width: Fill height: Fill show_bg: true draw_bg.color: #00000066}
                    View{width: Fill height: Fill align: Align{x: 0.5 y: 0.5} padding: 20
                        panel := RoundedView{width: Fill height: Fit flow: Down padding: 24 spacing: 16
                            draw_bg +: {color: theme.color_inset border_radius: 14.0}
                            modal_title := Text{text: "Alarm" draw_text.text_style: theme.font_bold{font_size: 21}}
                            modal_time := TabularLabel{width: Fill height: 52 align_x: 0.0 draw_text.text_style: Light{font_size: 33}}
                            modal_label := Secondary{width: Fill max_lines: 2 text_overflow: TextOverflow.Ellipsis draw_text.text_style.font_size: 12.75}
                            modal_primary := ModalAction{text: "Snooze 5 min"}
                            modal_secondary := ModalAction{text: "Stop"}
                        }
                    }
                }
            }
            tile: View{width: Fill height: Fill flow: Overlay
                show_bg: true draw_bg.color: theme.color_inset
                analog := View{width: Fill height: Fill align: Align{x: 0.5 y: 0.5}
                    face_tile := ClockFace{width: 154 height: 154 numeral_size: 9.0}
                }
                digital := View{visible: false width: Fill height: Fill flow: Down padding: 16
                    place := Secondary{draw_text.text_style: theme.font_bold{font_size: 9.75}}
                    time_tile := TabularLabel{width: Fill height: 58 margin: Inset{top: 12} align_x: 0.0 draw_text.text_style: Light{font_size: 34.5}}
                    date_tile := Text{margin: Inset{top: 10} draw_text.text_style.font_size: 9.75}
                    extra_tile := Text{margin: Inset{top: 5} draw_text.color: #c86400 draw_text.text_style: theme.font_bold{font_size: 8.25}}
                }
                activity := View{visible: false width: Fill height: Fill flow: Down align: Align{x: 0.5} padding: Inset{top: 20}
                    act_ring := TimerRing{width: 96 height: 96 draw_ring.stroke: 3.0 readout.text_style.font_size: 21 status.text_style.font_size: 0.75}
                    act_title := Text{width: Fill max_lines: 1 text_overflow: TextOverflow.Ellipsis align: Align{x: 0.5 y: 0.5} margin: Inset{top: 8} draw_text.text_style: theme.font_bold{font_size: 9.75}}
                    act_status := Secondary{margin: Inset{top: 5} draw_text.text_style.font_size: 9}
                }
            }
        }
    }
}

/// Each storage key admits edits only after a validated read. A write in
/// flight owns one snapshot, and a newer edit stays dirty until its turn.
#[derive(Default)]
struct Stored {
    load: Option<StorageRequestId>,
    write: Option<StorageRequestId>,
    ready: bool,
    dirty: bool,
    failed: bool,
}

impl Stored {
    fn loaded<T>(&mut self, response: &StorageResponse, decode: impl FnOnce(&[u8]) -> Option<T>) -> Option<T>
    where T: Default {
        if self.load != Some(response.request_id) { return None; }
        self.load = None;
        let value = match &response.result {
            Ok(StorageResult::Value(Some(bytes))) => decode(bytes),
            Ok(StorageResult::Value(None)) => Some(T::default()),
            _ => None,
        };
        self.ready = value.is_some();
        self.failed = !self.ready;
        value
    }

    fn acknowledged(&mut self, response: &StorageResponse) {
        if self.write == Some(response.request_id) {
            self.write = None;
            self.failed = !self.dirty && !matches!(response.result, Ok(StorageResult::Unit));
            self.dirty |= self.failed;
        }
    }

    fn pending(&self) -> bool { self.dirty || self.write.is_some() }

    fn submit(&mut self, store: impl FnOnce() -> StorageRequestId) {
        if self.ready && self.dirty && !self.failed && self.write.is_none() {
            self.write = Some(store());
            self.dirty = false;
        }
    }

    fn retry(&mut self, read: impl FnOnce() -> StorageRequestId) {
        if !self.failed { return; }
        self.failed = false;
        if !self.ready { self.load = Some(read()); }
    }
}

#[derive(Default)]
pub(crate) struct ClockData {
    alarm: AlarmBook,
    alarms: Stored,
    tile_face: TileFace,
    tile: Stored,
}

impl ClockData {
    pub(crate) fn acknowledge(&mut self, response: &StorageResponse) {
        self.alarms.acknowledged(response);
        self.tile.acknowledged(response);
    }

    pub(crate) fn flush(&mut self, cx: &mut Cx, storage: &StorageHandle) {
        self.alarms.submit(|| storage.set(cx, "alarms", self.alarm.encode()));
        self.tile.submit(|| storage.set(cx, "tile_face", self.tile_face.encode()));
    }

    pub(crate) fn pending(&self) -> bool { self.alarms.pending() || self.tile.pending() }
}

fn day_buttons() -> [&'static [LiveId]; 7] {
    [ids!(mon), ids!(tue), ids!(wed), ids!(thu), ids!(fri), ids!(sat), ids!(sun)]
}

const REPEATS: [u8; 4] = [DAILY, 0, WEEKDAYS, 96];

/// The clock, the alarm book, the stopwatch and the countdown timer: one
/// widget with two resident faces (`app_view`, a `HostedView`). Owns
/// everything the standalone window's `App` used to own, so a module host
/// gets the same clock.
#[derive(Script, ScriptHook, Widget)]
pub struct ClockView {
    #[deref]
    view: View,
    /// Set once, on the first event or draw: a window seats this widget
    /// before its `Startup` event, a module host after `create` mints it.
    #[rust]
    started: bool,
    /// One wake for the earliest visible change or deadline.
    #[rust]
    tick: Option<Timer>,
    /// Only while a running tool is visible.
    #[rust]
    fast: Option<Timer>,
    #[rust]
    stopwatch: Stopwatch,
    #[rust]
    countdown: Countdown,
    #[rust]
    last_time: Option<LocalTime>,
    #[rust]
    mode: usize,
    #[rust]
    data: ClockData,
    #[rust]
    alarm_edit_id: Option<u64>,
    #[rust]
    edit_days: u8,
    #[rust]
    paused: bool,
    #[rust]
    alarm_signal: Arc<AtomicBool>,
    /// The default output, and whether it is open: only while the alarm
    /// sound plays (an open output runs its callback, and keeps the sound
    /// hardware awake, even for silence).
    #[rust]
    output_devices: Vec<AudioDeviceId>,
    #[rust]
    output_open: bool,
    #[rust]
    last_size: Vec2d,
    #[rust]
    last_face: HostedViewMode,
    /// The host shows this window parked and small (`set_compact`): the
    /// tile face is one row, the time and the date.
    #[rust]
    compact: bool,
    /// The last sizing was landscape (the stopwatch reads it for its split).
    #[rust]
    landscape: bool,
    /// The pages' width inside the side margins, at the last sizing.
    #[rust]
    page_w: f64,
    /// The theme ink the secondary text was last derived from.
    #[rust]
    last_ink: Vec4f,
    /// The stopwatch column width last applied (None = Fill), to re-lay it
    /// only when laps appear or go.
    #[rust]
    sw_split: Option<Option<f64>>,
    /// The editor sheet's slide, 0 closed … 1 open, and its direction.
    #[rust]
    sheet_open: bool,
    #[rust]
    sheet_pos: f64,
    #[rust]
    sheet_start: f64,
    #[rust]
    sheet_from: f64,
    #[rust]
    sheet_frame: NextFrame,
    /// The instance's storage jail (module) or its own namespace
    /// (standalone): alarms and the tile face persist there. Set before
    /// the first event by the module's `create` or the standalone
    /// window's startup.
    #[rust]
    storage: Option<StorageHandle>,
}

impl ClockView {
    /// A host handed this instance its storage: alarms load from and save
    /// to it from now on.
    pub fn set_storage(&mut self, cx: &mut Cx, storage: StorageHandle) {
        if let Some(data) = crate::module::resume(cx, &storage) {
            self.data = data;
            self.data.alarms.dirty |= self.data.alarm.tick(now_secs());
        }
        if !self.data.alarms.ready { self.data.alarms.load = Some(storage.get(cx, "alarms")); }
        if !self.data.tile.ready { self.data.tile.load = Some(storage.get(cx, "tile_face")); }
        self.storage = Some(storage);
        if self.started {
            self.refresh_alarm(cx);
            self.storage_status(cx);
            self.rearm(cx);
        }
    }

    /// The host shows this window small, parked beside the work (`on`), or
    /// at full size again. Compact is the digital tile face as one row; the host
    /// gives the window the form's size (`compact_forms`, answered in `main.rs`).
    pub fn set_compact(&mut self, cx: &mut Cx, on: bool) {
        if self.compact == on {
            return;
        }
        self.compact = on;
        // Size the faces again whatever size the window ends up at.
        self.last_size = Vec2d::default();
        self.refresh_tile(cx);
        self.view.redraw(cx);
    }

    /// The face the host asked for (`HostedViewMode`, read off the
    /// embedded `HostedView`).
    pub fn face(&self, cx: &Cx) -> HostedViewMode {
        self.view.widget(cx, ids!(app_view)).borrow::<HostedView>().map(|h| h.mode()).unwrap_or_default()
    }

    /// One line for the assistant: local time and date, the next alarm,
    /// and whether a timer or the stopwatch is running.
    pub fn ai_summary(&self) -> String {
        let now = LocalTime::now();
        let mut parts = vec![format!("{} · {}", now.hm(), now.date_text())];
        if !self.data.alarms.ready {
            parts.push(if self.data.alarms.failed { "alarms unavailable" } else { "loading alarms" }.to_string());
        } else if matches!(self.data.alarm.active(), Some(Alert::Alarm(_))) {
            parts.push("an alarm is ringing now".to_string());
        } else if let Some((next, at)) = self.data.alarm.next() {
            parts.push(format!("next alarm {} · {}", local_or_utc(at).hm(), next.repeat()));
        } else {
            parts.push("no alarm set".to_string());
        }
        if self.countdown.running() {
            parts.push(format!("timer running, {} left", hh_mm_ss(self.countdown.remaining())));
        } else if self.countdown.finished() {
            parts.push("timer done".to_string());
        }
        if self.stopwatch.running() {
            parts.push(format!("stopwatch running at {}", stopwatch_text(self.stopwatch.elapsed())));
        } else if self.stopwatch.elapsed() > 0.0 {
            parts.push(format!("stopwatch paused at {}", stopwatch_text(self.stopwatch.elapsed())));
        }
        parts.join(" · ")
    }

    /// The clock as the assistant reads it: time, alarms, timer, stopwatch.
    pub(crate) fn ai_state(&self) -> Value {
        let now = LocalTime::now();
        let alarms = self.data.alarm.specs().iter().map(|alarm| json::obj(vec![
            ("id", Value::Int(alarm.id as i64)),
            ("time", json::s(alarm.time())),
            ("label", json::s(&alarm.label)),
            ("repeat", json::s(alarm.repeat())),
            ("enabled", Value::Bool(alarm.enabled)),
        ])).collect();
        json::obj(vec![
            ("time", json::s(now.hm())),
            ("date", json::s(now.date_text())),
            ("alarms_loaded", Value::Bool(self.data.alarms.ready)),
            ("alarms", Value::Arr(alarms)),
            ("timer", json::obj(vec![
                ("active", Value::Bool(self.countdown.active())),
                ("running", Value::Bool(self.countdown.running())),
                ("finished", Value::Bool(self.countdown.finished())),
                ("remaining_seconds", Value::Int(self.countdown.remaining().ceil() as i64)),
                ("label", json::s(&self.countdown.label)),
            ])),
            ("stopwatch", json::obj(vec![
                ("running", Value::Bool(self.stopwatch.running())),
                ("elapsed_seconds", Value::Int(self.stopwatch.elapsed() as i64)),
            ])),
        ])
    }

    /// Start a countdown, replacing any current one.
    pub(crate) fn ai_set_timer(&mut self, cx: &mut Cx, seconds: u64, label: String) {
        self.ensure_started(cx);
        self.data.alarm.clear_timer_alerts();
        self.countdown.label = label;
        self.countdown.start(seconds as f64);
        self.ai_timer_changed(cx);
    }

    /// False when there was no timer to cancel.
    pub(crate) fn ai_cancel_timer(&mut self, cx: &mut Cx) -> bool {
        self.ensure_started(cx);
        if !self.countdown.active() {
            return false;
        }
        self.data.alarm.clear_timer_alerts();
        self.countdown.cancel();
        self.ai_timer_changed(cx);
        true
    }

    fn ai_timer_changed(&mut self, cx: &mut Cx) {
        self.refresh_modal(cx);
        self.refresh_countdown(cx);
        self.refresh_tile(cx);
        self.rearm(cx);
    }

    /// Add an alarm the way the editor sheet does. False until the saved
    /// book has loaded, so a new alarm cannot replace it.
    pub(crate) fn ai_set_alarm(&mut self, cx: &mut Cx, hour: u32, minute: u32, label: String, days: u8) -> bool {
        self.ensure_started(cx);
        if !self.data.alarms.ready {
            return false;
        }
        let now = now_secs();
        self.data.alarm.save(None, hour, minute, label, days, now);
        self.alarms_modified(cx, now);
        true
    }

    /// Stop the UI and sound. Only pending writes may outlive the isolate.
    pub fn shutdown(&mut self, cx: &mut Cx) {
        self.alarm_signal.store(false, Ordering::Relaxed);
        self.set_output(cx, false);
        self.flush(cx);
        if let Some(storage) = self.storage.take() {
            if self.pending_write() {
                self.data.alarm.clear_alerts();
                crate::module::suspend(cx, storage, std::mem::take(&mut self.data));
            }
        }
        if let Some(t) = self.tick.take() {
            cx.stop_timer(t);
        }
        if let Some(t) = self.fast.take() {
            cx.stop_timer(t);
        }
    }

    fn select_mode(&mut self, cx: &mut Cx, mode: usize, animate: bool) {
        self.mode = mode.min(3);
        let (page, title) = match self.mode {
            0 => (live_id!(clock_page), "Clock"),
            1 => (live_id!(alarm_page), "Alarms"),
            2 => (live_id!(stopwatch_page), "Stopwatch"),
            _ => (live_id!(timer_page), "Timer"),
        };
        self.view.page_flip(cx, ids!(modes)).set_active_page(cx, page);
        self.view.label(cx, ids!(title)).set_text(cx, title);
        if let Some(mut tabs) = self.view.widget(cx, ids!(tabs)).borrow_mut::<PhoneTabs>() {
            tabs.set_active(cx, self.mode, animate);
        }
        // The heading's trailing action: the overflow on Clock, Add on Alarms.
        self.view.widget(cx, ids!(more_action)).set_visible(cx, self.mode == 0);
        self.view.widget(cx, ids!(alarm_add)).set_visible(cx, self.mode == 1);
        self.set_menu(cx, false);
        self.rearm(cx);
        match self.mode {
            0 => self.refresh_clock(cx, true),
            2 => self.refresh_stopwatch(cx),
            3 => self.refresh_countdown(cx),
            _ => {}
        }
        self.view.redraw(cx);
    }

    /// The heading's overflow menu (the home tile's face).
    fn set_menu(&mut self, cx: &mut Cx, open: bool) {
        let layer = self.view.widget(cx, ids!(menu_layer));
        if layer.visible() != open {
            layer.set_visible(cx, open);
            self.view.redraw(cx);
        }
    }

    fn menu_open(&self, cx: &Cx) -> bool {
        self.view.widget(cx, ids!(menu_layer)).visible()
    }

    // ---- the alarm editor sheet ----

    fn open_editor(&mut self, cx: &mut Cx, id: Option<u64>) {
        if !self.data.alarms.ready { return; }
        self.alarm_edit_id = id;
        let spec = id.and_then(|id| self.data.alarm.find(id)).cloned();
        let (hour, minute) = spec.as_ref().map(|a| (a.hour, a.minute)).unwrap_or((7, 0));
        if let Some(mut wheel) = self.view.widget(cx, ids!(alarm_wheel)).borrow_mut::<TimeWheel>() {
            wheel.set_time(cx, hour, minute);
        }
        self.view.text_input(cx, ids!(alarm_label)).set_text(cx, spec.as_ref().map(|a| a.label.as_str()).unwrap_or(""));
        self.view.label(cx, ids!(editor_title)).set_text(cx, if id.is_some() { "Edit alarm" } else { "New alarm" });
        self.edit_days = spec.as_ref().and_then(|a| a.days).unwrap_or(DAILY);
        let kind = match self.edit_days { DAILY => 0, 0 => 1, WEEKDAYS => 2, 96 => 3, _ => 4 };
        self.view.drop_down(cx, ids!(repeat)).set_selected_item(cx, kind);
        self.repeat_controls(cx, kind);
        self.set_sheet(cx, true);
    }

    fn sync_layers(&mut self, cx: &mut Cx) {
        let modal = self.data.alarm.active().is_some();
        let sheet = self.sheet_open || self.sheet_pos > 0.0;
        self.view.widget(cx, ids!(modal)).set_visible(cx, modal);
        self.view.widget(cx, ids!(sheet_layer)).set_visible(cx, sheet && !modal);
        self.view.widget(cx, ids!(tabs_bar)).set_visible(cx, !sheet && !modal);
    }

    fn set_sheet(&mut self, cx: &mut Cx, open: bool) {
        if self.sheet_open == open {
            return;
        }
        self.sheet_open = open;
        self.sheet_from = self.sheet_pos;
        self.sheet_start = Cx::monotonic_now();
        self.sync_layers(cx);
        self.sheet_frame = cx.new_next_frame();
        self.apply_sheet(cx);
    }

    fn ease_open(t: f64) -> f64 {
        let u = 1.0 - t.clamp(0.0, 1.0);
        1.0 - u * u * u
    }

    fn ease_close(t: f64) -> f64 {
        let t = t.clamp(0.0, 1.0);
        t * t * t
    }

    fn step_sheet(&mut self, cx: &mut Cx) {
        let secs = if self.sheet_open { SHEET_OPEN_SECS } else { SHEET_CLOSE_SECS };
        let t = ((Cx::monotonic_now() - self.sheet_start) / secs).clamp(0.0, 1.0);
        let target = if self.sheet_open { 1.0 } else { 0.0 };
        let e = if self.sheet_open { Self::ease_open(t) } else { Self::ease_close(t) };
        self.sheet_pos = self.sheet_from + (target - self.sheet_from) * e;
        if t < 1.0 {
            self.sheet_frame = cx.new_next_frame();
        } else {
            self.sheet_pos = target;
            self.sync_layers(cx);
        }
        self.apply_sheet(cx);
    }

    fn apply_sheet(&mut self, cx: &mut Cx) {
        // The sheet slides up from below its own height; the scrim fades with it.
        let sheet_h = self.view.widget(cx, ids!(sheet)).area().rect(cx).size.y.max(560.0);
        let offset = (1.0 - self.sheet_pos) * sheet_h;
        let mut sheet = self.view.widget(cx, ids!(sheet));
        // Top and bottom margins paired: the bottom-anchored sheet moves
        // down by `offset` without its layout extent changing.
        script_apply_eval!(cx, sheet, { margin.top: #(offset) margin.bottom: #(-offset) });
        let alpha = (0.4 * self.sheet_pos) as f32;
        let mut scrim = self.view.widget(cx, ids!(scrim));
        script_apply_eval!(cx, scrim, { draw_bg.color: #(vec4(0.0, 0.0, 0.0, alpha)) });
        self.view.redraw(cx);
    }

    fn repeat_controls(&mut self, cx: &mut Cx, kind: usize) {
        let custom = kind == 4;
        self.view.widget(cx, ids!(custom_days)).set_visible(cx, custom);
        self.view.button(cx, ids!(alarm_save)).set_enabled(cx, !custom || self.edit_days != 0);
        if custom {
            for (day, id) in day_buttons().into_iter().enumerate() {
                let name = makepad_civil_time::WEEKDAY_ABBR[day];
                let label = if self.edit_days & (1 << day) == 0 { name.to_string() } else { format!("✓{name}") };
                self.view.button(cx, id).set_text(cx, &label);
            }
        }
    }

    fn save_alarm(&mut self, cx: &mut Cx) {
        if !self.data.alarms.ready { return; }
        let time = self.view.widget(cx, ids!(alarm_wheel)).borrow::<TimeWheel>().map(|wheel| wheel.time()).unwrap_or((7, 0));
        let label = self.view.text_input(cx, ids!(alarm_label)).text();
        if label.len() > 512 {
            self.view.label(cx, ids!(editor_title)).set_text(cx, "Label too long");
            return;
        }
        let kind = self.view.drop_down(cx, ids!(repeat)).selected_item();
        let days = REPEATS.get(kind).copied().unwrap_or(self.edit_days);
        let now = now_secs();
        self.data.alarm.save(self.alarm_edit_id, time.0, time.1, label, days, now);
        self.alarms_modified(cx, now);
        self.set_sheet(cx, false);
    }

    fn alarms_modified(&mut self, cx: &mut Cx, now: i64) {
        self.data.alarm.tick(now);
        self.data.alarms.dirty = true;
        self.flush(cx);
        self.refresh_alarm(cx);
        self.rearm(cx);
    }

    fn flush(&mut self, cx: &mut Cx) {
        let Some(storage) = self.storage.as_ref() else { return };
        self.data.flush(cx, storage);
    }

    pub fn pending_write(&self) -> bool {
        self.data.pending()
    }

    pub fn save_failed(&self) -> bool {
        (self.data.alarms.failed && self.data.alarms.dirty) || (self.data.tile.failed && self.data.tile.dirty)
    }

    fn storage_status(&mut self, cx: &mut Cx) {
        let retry = self.view.button(cx, ids!(storage_retry));
        let message = if self.save_failed() {
            "Clock changes unsaved · Retry"
        } else if self.data.alarms.failed {
            "Cannot load alarms · Retry"
        } else if self.data.tile.failed {
            "Cannot load tile · Retry"
        } else { "" };
        retry.set_text(cx, message);
        self.view.widget(cx, ids!(storage_retry)).set_visible(cx, !message.is_empty());
        self.view.button(cx, ids!(alarm_add)).set_enabled(cx, self.data.alarms.ready);
        self.view.button(cx, ids!(tile_face_action)).set_enabled(cx, self.data.tile.ready);
        self.view.widget(cx, ids!(alarm_list)).set_visible(cx, self.data.alarms.ready);
        if !self.data.alarms.ready {
            self.view.label(cx, ids!(na_time)).set_text(cx, "Alarms");
            let status = if self.data.alarms.failed { "Unavailable" } else { "Loading…" };
            self.view.label(cx, ids!(na_repeat)).set_text(cx, status);
        }
    }

    fn on_storage(&mut self, cx: &mut Cx, responses: &[StorageResponse]) {
        for response in responses {
            if let Some(mut book) = self.data.alarms.loaded(response, AlarmBook::decode) {
                if self.countdown.finished() { book.timer_expired(); }
                self.data.alarm = book;
                self.data.alarms.dirty = self.data.alarm.tick(now_secs());
                self.refresh_alarm(cx);
                self.rearm(cx);
            }
            if let Some(tile) = self.data.tile.loaded(response, |bytes| match bytes {
                b"digital" => Some(TileFace::Digital),
                b"analog" => Some(TileFace::Analog),
                _ => None,
            }) {
                self.data.tile_face = tile;
                self.refresh_tile(cx);
            }
            self.data.acknowledge(response);
        }
        self.flush(cx);
        self.storage_status(cx);
    }

    fn toggle_tile_face(&mut self, cx: &mut Cx) {
        if !self.data.tile.ready { return; }
        self.data.tile_face = match self.data.tile_face {
            TileFace::Analog => TileFace::Digital,
            TileFace::Digital => TileFace::Analog,
        };
        self.data.tile.dirty = true;
        self.flush(cx);
        self.refresh_tile(cx);
    }

    // ---- refreshes ----

    fn refresh_alarm(&mut self, cx: &mut Cx) {
        if let Some(mut list) = self.view.widget(cx, ids!(alarm_list)).borrow_mut::<AlarmList>() {
            list.set_rows(cx, self.data.alarm.specs());
        }
        match self.data.alarm.next() {
            Some((next, at)) => {
                let label = if next.label.trim().is_empty() { "Alarm".to_string() } else { next.label.clone() };
                self.view.label(cx, ids!(na_time)).set_text(cx, &format!("{} · {}", local_or_utc(at).hm(), label));
                self.view.label(cx, ids!(na_repeat)).set_text(cx, &next.repeat());
            }
            None => {
                self.view.label(cx, ids!(na_time)).set_text(cx, "Add an alarm");
                self.view.label(cx, ids!(na_repeat)).set_text(cx, "No alarm set");
            }
        }
        self.refresh_modal(cx);
        self.refresh_tile(cx);
    }

    /// Open the default output while the alarm sound plays, close it after.
    fn set_output(&mut self, cx: &mut Cx, open: bool) {
        if open != self.output_open {
            self.output_open = open;
            if open {
                alarm::install_sound(cx, self.alarm_signal.clone());
                cx.use_audio_outputs(&self.output_devices);
            } else if Arc::strong_count(&self.alarm_signal) > 1 {
                // A replaced callback no longer owns the default output.
                cx.use_audio_outputs(&[]);
            }
        }
    }

    /// The centred panel for a ringing alarm or a finished timer.
    fn refresh_modal(&mut self, cx: &mut Cx) {
        let active = self.data.alarm.active();
        self.alarm_signal.store(active.is_some(), Ordering::Relaxed);
        self.set_output(cx, active.is_some());
        self.sync_layers(cx);
        if let Some(Alert::Alarm(id)) = active {
            let Some(spec) = self.data.alarm.find(id) else { return };
            self.view.label(cx, ids!(modal_title)).set_text(cx, "Alarm");
            if let Some(mut t) = self.view.widget(cx, ids!(modal_time)).borrow_mut::<TabularLabel>() {
                t.set_text(cx, &spec.time());
            }
            let label = if spec.label.trim().is_empty() { spec.repeat() } else { spec.label.clone() };
            self.view.label(cx, ids!(modal_label)).set_text(cx, &label);
            self.view.button(cx, ids!(modal_primary)).set_text(cx, "Snooze 5 min");
            self.view.button(cx, ids!(modal_secondary)).set_text(cx, "Stop");
        } else if active == Some(Alert::Timer) {
            self.view.label(cx, ids!(modal_title)).set_text(cx, "Timer");
            if let Some(mut t) = self.view.widget(cx, ids!(modal_time)).borrow_mut::<TabularLabel>() {
                t.set_text(cx, &hh_mm_ss(self.countdown.preset));
            }
            let label = if self.countdown.label.trim().is_empty() { "Time is up".to_string() } else { self.countdown.label.clone() };
            self.view.label(cx, ids!(modal_label)).set_text(cx, &label);
            self.view.button(cx, ids!(modal_primary)).set_text(cx, "Repeat");
            self.view.button(cx, ids!(modal_secondary)).set_text(cx, "Stop");
        }
    }

    fn refresh_world(&mut self, cx: &mut Cx, now: i64) {
        if self.face(cx) != HostedViewMode::Full || self.mode != 0 { return; }
        let query = self.view.text_input(cx, ids!(world_search)).text();
        if let Some(mut list) = self.view.widget(cx, ids!(world)).borrow_mut::<crate::world::WorldList>() {
            list.update(cx, now, &query);
        }
    }

    fn refresh_clock(&mut self, cx: &mut Cx, force: bool) {
        let instant = now_secs();
        let now = LocalTime::from_wall(local_or_utc(instant));
        let minute = |t: LocalTime| (t.year, t.month, t.day, t.hour, t.minute);
        if force || self.last_time.map(minute) != Some(minute(now)) {
            self.refresh_world(cx, instant);
        }
        if !force && self.last_time == Some(now) {
            return;
        }
        // Showing only the tile (no second hand, minutes on the digital
        // face): a new second changes nothing it shows, and redrawing the
        // full face behind it made the app (and its host) repaint every
        // second at rest. The full face catches up when it shows (`force`).
        if !force && self.face(cx) == HostedViewMode::Tile && self.last_time.map(minute) == Some(minute(now)) {
            return;
        }
        self.last_time = Some(now);
        for id in [ids!(face_full), ids!(face_tile)] {
            if let Some(mut face) = self.view.widget(cx, id).borrow_mut::<ClockFace>() {
                face.set_time(cx, now.hour, now.minute, now.second);
            }
        }
        if let Some(mut t) = self.view.widget(cx, ids!(time_full)).borrow_mut::<TabularLabel>() {
            t.set_text(cx, &now.hm());
        }
        let date = if now.zoned { now.date_text() } else { format!("{} · UTC", now.date_text().trim_end_matches(" (UTC)")) };
        self.view.label(cx, ids!(date_full)).set_text(cx, &date);
        if let Some(mut t) = self.view.widget(cx, ids!(time_tile)).borrow_mut::<TabularLabel>() {
            t.set_text(cx, &now.hm());
        }
        self.view.label(cx, ids!(date_tile)).set_text(cx, &now.date_text());
        self.view.label(cx, ids!(place)).set_text(cx, if now.zoned { "Local time" } else { "UTC" });
    }

    fn set_action(&mut self, cx: &mut Cx, id: &[LiveId], text: &str, tone: Option<Vec4f>, enabled: bool) {
        let button = self.view.button(cx, id);
        button.set_text(cx, text);
        button.set_enabled(cx, enabled);
        let tone = tone.unwrap_or(vec4(0.0, 0.0, 0.0, 0.0));
        let mut b = self.view.widget(cx, id);
        script_apply_eval!(cx, b, { draw_bg.tone: #(tone) draw_text.tone: #(tone) });
    }

    fn draw_elapsed(&mut self, cx: &mut Cx) {
        if let Some(mut t) = self.view.widget(cx, ids!(sw_readout)).borrow_mut::<TabularLabel>() {
            t.set_text(cx, &stopwatch_text(self.stopwatch.elapsed()));
        }
        if let Some(mut list) = self.view.widget(cx, ids!(laps)).borrow_mut::<LapList>() {
            list.set(cx, self.stopwatch.laps(), self.stopwatch.current_lap());
        }
    }

    fn refresh_stopwatch(&mut self, cx: &mut Cx) {
        let start = vec4(0.094, 0.482, 0.212, 1.0);
        let stop = vec4(0.773, 0.184, 0.208, 1.0);
        self.draw_elapsed(cx);
        let running = self.stopwatch.running();
        let has_time = self.stopwatch.elapsed() > 0.0;
        self.set_action(cx, ids!(sw_left), if running { "Lap" } else { "Reset" }, None, running || has_time);
        self.set_action(cx, ids!(sw_right), if running { "Stop" } else { "Start" }, Some(if running { stop } else { start }), true);
        self.layout_stopwatch(cx);
        self.refresh_tile(cx);
    }

    fn draw_remaining(&mut self, cx: &mut Cx) {
        let status = if self.countdown.finished() {
            "Done".to_string()
        } else if self.countdown.running() {
            ends_text(now_secs(), self.countdown.remaining(), local_or_utc)
        } else {
            "Paused".to_string()
        };
        if let Some(mut ring) = self.view.widget(cx, ids!(ring)).borrow_mut::<TimerRing>() {
            ring.set(cx, self.countdown.fraction(), &hh_mm_ss(self.countdown.remaining()), &status);
        }
    }

    fn refresh_countdown(&mut self, cx: &mut Cx) {
        let active = self.countdown.active();
        self.view.page_flip(cx, ids!(timer_page)).set_active_page(cx, if active { live_id!(running) } else { live_id!(setup) });
        self.draw_remaining(cx);
        let start = vec4(0.094, 0.482, 0.212, 1.0);
        let stop = vec4(0.773, 0.184, 0.208, 1.0);
        let running = self.countdown.running();
        self.set_action(cx, ids!(timer_pause), if running { "Pause" } else { "Resume" }, Some(if running { stop } else { start }), !self.countdown.finished());
        self.set_action(cx, ids!(timer_cancel), "Cancel", None, true);
        self.view.widget(cx, ids!(timer_reset)).set_visible(cx, active && !running && !self.countdown.finished());
        // Setup: Start is disabled at a zero duration.
        let duration = self.view.widget(cx, ids!(duration_wheel)).borrow::<TimeWheel>().map(|w| w.duration()).unwrap_or(0);
        self.set_action(cx, ids!(timer_start), "Start", Some(start), duration > 0);
        self.rearm(cx);
        self.refresh_tile(cx);
    }

    fn current_activity(&self) -> Activity {
        let alert = self.data.alarm.active();
        activity(matches!(alert, Some(Alert::Alarm(_))), alert == Some(Alert::Timer), self.countdown.active(), self.stopwatch.running())
    }

    /// The tile: whichever activity is live, else the chosen clock face.
    fn refresh_tile(&mut self, cx: &mut Cx) {
        let act = self.current_activity();
        let (analog, digital, activity_face) = match act {
            Activity::Clock => (self.data.tile_face == TileFace::Analog && !self.compact, self.data.tile_face == TileFace::Digital || self.compact, false),
            Activity::StopwatchRunning | Activity::AlarmRinging => (false, true, false),
            Activity::TimerDone | Activity::TimerRunning => (false, false, true),
        };
        self.view.widget(cx, ids!(analog)).set_visible(cx, analog);
        self.view.widget(cx, ids!(digital)).set_visible(cx, digital);
        self.view.widget(cx, ids!(activity)).set_visible(cx, activity_face);
        // The compact row keeps the time and the date; the captions go.
        self.view.widget(cx, ids!(place)).set_visible(cx, !self.compact);
        self.view.widget(cx, ids!(extra_tile)).set_visible(cx, !self.compact);
        match act {
            Activity::StopwatchRunning => {
                self.view.label(cx, ids!(place)).set_text(cx, "Stopwatch");
                if let Some(mut t) = self.view.widget(cx, ids!(time_tile)).borrow_mut::<TabularLabel>() {
                    t.set_text(cx, &hh_mm_ss(self.stopwatch.elapsed().floor()));
                }
                self.view.label(cx, ids!(extra_tile)).set_text(cx, "Running");
            }
            Activity::AlarmRinging => {
                self.view.label(cx, ids!(place)).set_text(cx, "Alarm");
                self.view.label(cx, ids!(extra_tile)).set_text(cx, "Ringing · tap to open");
            }
            Activity::TimerDone | Activity::TimerRunning => {
                if let Some(mut ring) = self.view.widget(cx, ids!(act_ring)).borrow_mut::<TimerRing>() {
                    ring.set(cx, self.countdown.fraction(), &hh_mm_ss(self.countdown.remaining()), "");
                }
                let title = if self.countdown.label.trim().is_empty() { "Timer".to_string() } else { self.countdown.label.clone() };
                self.view.label(cx, ids!(act_title)).set_text(cx, &title);
                let status = if self.countdown.finished() { "Done".to_string() } else if self.countdown.running() { ends_text(now_secs(), self.countdown.remaining(), local_or_utc) } else { "Paused".into() };
                self.view.label(cx, ids!(act_status)).set_text(cx, &status);
            }
            Activity::Clock => {
                let now = LocalTime::now();
                self.view.label(cx, ids!(place)).set_text(cx, if now.zoned { "Local time" } else { "UTC" });
                if let Some(mut t) = self.view.widget(cx, ids!(time_tile)).borrow_mut::<TabularLabel>() {
                    t.set_text(cx, &now.hm());
                }
                let extra = self.data.alarm.next().map(|(_, at)| format!("Alarm {}", local_or_utc(at).hm())).unwrap_or_default();
                self.view.label(cx, ids!(extra_tile)).set_text(cx, &extra);
            }
        }
        self.view.button(cx, ids!(tile_face_action)).set_text(cx, if self.data.tile_face == TileFace::Analog { "Digital home tile" } else { "Analog home tile" });
        if let Some(mut face) = self.view.widget(cx, ids!(face_tile)).borrow_mut::<ClockFace>() {
            face.set_show_seconds(cx, false);
        }
    }

    /// Landscape: with laps, the readout and buttons in a 360 pt column
    /// left of them; without, that column alone, centred at 400 pt.
    fn layout_stopwatch(&mut self, cx: &mut Cx) {
        let split = self.landscape && self.stopwatch.current_lap().is_some();
        let width = if !self.landscape { None } else if split { Some((self.page_w * 0.5).min(360.0)) } else { Some(self.page_w.min(400.0)) };
        if self.sw_split == Some(width) {
            return;
        }
        self.sw_split = Some(width);
        let mut top = self.view.widget(cx, ids!(sw_top));
        match width {
            Some(width) => script_apply_eval!(cx, top, { width: #(width) }),
            None => script_apply_eval!(cx, top, { width: mod.turtle.Fill }),
        }
        self.view.widget(cx, ids!(laps_wrap)).set_visible(cx, !self.landscape || split);
    }

    /// One fast interval only for visible motion. The tile displays whole
    /// seconds during an activity, otherwise it only changes by the minute.
    fn rearm(&mut self, cx: &mut Cx) {
        let full = self.face(cx) == HostedViewMode::Full;
        let visible = !self.paused && self.data.alarm.active().is_none();
        let motion = match self.mode {
            2 => self.stopwatch.running(),
            3 => self.countdown.running(),
            _ => false,
        };
        if full && visible && motion {
            if self.fast.is_none() {
                self.fast = Some(cx.start_interval(1.0 / 30.0));
            }
        } else if let Some(t) = self.fast.take() {
            cx.stop_timer(t);
        }

        if let Some(t) = self.tick.take() { cx.stop_timer(t); }
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_secs_f64();
        let mut wake = f64::INFINITY;
        if visible && (full && self.mode == 0 || !full && (self.countdown.running() || self.stopwatch.running())) {
            wake = 1.0 - now.fract();
        } else if !full && !self.paused {
            wake = 60.0 - now.rem_euclid(60.0);
        }
        if let Some((_, at)) = self.data.alarm.next() {
            wake = wake.min(at as f64 - now);
        }
        if self.countdown.running() {
            wake = wake.min(self.countdown.remaining());
        }
        if wake.is_finite() { self.tick = Some(cx.start_timeout(wake.max(0.001))); }
    }

    fn settle_timer(&mut self, cx: &mut Cx, toggle: bool) {
        if self.countdown.settle(Instant::now(), toggle) {
            self.data.alarm.timer_expired();
            self.refresh_modal(cx);
            self.refresh_countdown(cx);
        } else if toggle {
            self.refresh_countdown(cx);
        }
    }

    fn wake(&mut self, cx: &mut Cx) {
        let next = |book: &AlarmBook| book.next().map(|(spec, at)| (spec.id, at));
        let before = next(&self.data.alarm);
        let fired = self.data.alarm.tick(now_secs());
        if fired {
            self.data.alarms.dirty = true;
            self.flush(cx);
        }
        if fired || before != next(&self.data.alarm) { self.refresh_alarm(cx); }
        self.settle_timer(cx, false);
        if !self.paused {
            if self.face(cx) == HostedViewMode::Tile {
                self.refresh_clock(cx, false);
                self.refresh_tile(cx);
            } else if self.mode == 0 {
                self.refresh_clock(cx, false);
            }
        }
        self.rearm(cx);
    }

    /// The date and the alarm card's caption in the theme's ink at 72 %:
    /// the theme's disabled grey reads at under 3:1 on the inset surfaces
    /// (1.2:1 dark), this keeps ≥ 4.5:1 in both appearances. Re-derived
    /// whenever a restyle changes the ink.
    fn apply_secondary_ink(&mut self, cx: &mut Cx) {
        let Some(ink) = self.view.widget(cx, ids!(time_full)).borrow::<TabularLabel>().map(|t| t.ink()) else {
            return;
        };
        if ink == self.last_ink {
            return;
        }
        self.last_ink = ink;
        let secondary = vec4(ink.x, ink.y, ink.z, 0.72);
        for id in [ids!(date_full), ids!(na_repeat), ids!(modal_label)] {
            let mut w = self.view.widget(cx, id);
            script_apply_eval!(cx, w, { draw_text.color: #(secondary) });
        }
    }

    /// Face sizing off this widget's own draw rect: the tile viewport
    /// under a module host, the window's inner size standalone.
    fn apply_sizing(&mut self, cx: &mut Cx, size: Vec2d) {
        let landscape = size.x >= 650.0 && size.y < 500.0;
        // Type in makepad points: the design's logical sizes times 3/4.
        // Heading row 56 pt with a 28 pt title; 48 pt with 22 pt landscape.
        let (head_h, title_size) = if landscape { (48.0, 16.5) } else { (56.0, 21.0) };
        let mut head = self.view.widget(cx, ids!(head));
        script_apply_eval!(cx, head, { height: #(head_h) });
        let mut title = self.view.widget(cx, ids!(title));
        script_apply_eval!(cx, title, { draw_text.text_style.font_size: #(title_size) });
        // What the pages get: the viewport less the heading and the tab band,
        // and less the 16 pt side margins.
        let page_h = (size.y - head_h - 80.0).max(120.0);
        let page_w = (size.x - 32.0).max(120.0);
        let set_layout = |view: &mut View, flow: Flow, spacing: f64, align: Align| {
            view.layout.flow = flow;
            view.layout.spacing = spacing;
            view.layout.align = align;
        };
        let set_width = |cx: &mut Cx, mut w: WidgetRef, width: Option<f64>| match width {
            Some(width) => script_apply_eval!(cx, w, { width: #(width) }),
            None => script_apply_eval!(cx, w, { width: mod.turtle.Fill }),
        };

        // Clock: the 292 pt dial over a 56/64 time, a 14/20 date and the
        // 68 pt alarm card; landscape, a 192 pt dial left of a 40/48 time,
        // the date and a 64 pt card, 24 pt apart, the pair centred.
        let dial = if landscape { (page_h - 12.0).clamp(120.0, 192.0) } else { page_w.min(292.0) };
        let mut full = self.view.widget(cx, ids!(face_full));
        script_apply_eval!(cx, full, { width: #(dial) height: #(dial) });
        if let Some(mut page) = self.view.view(cx, ids!(clock_local)).borrow_mut() {
            if landscape {
                set_layout(&mut page, Flow::right(), 24.0, Align { x: 0.5, y: 0.5 });
                page.layout.padding = Inset { top: 0.0, bottom: 8.0, left: 0.0, right: 0.0 };
            } else {
                set_layout(&mut page, Flow::Down, 0.0, Align { x: 0.5, y: 0.0 });
                page.layout.padding = Inset { top: 8.0, bottom: 16.0, left: 0.0, right: 0.0 };
            }
        }
        if let Some(mut info) = self.view.view(cx, ids!(clock_info)).borrow_mut() {
            info.layout.align = Align { x: if landscape { 0.0 } else { 0.5 }, y: 0.0 };
        }
        set_width(cx, self.view.widget(cx, ids!(clock_info)), landscape.then_some((page_w - dial - 24.0).min(320.0)));
        let (time_size, time_h, time_top, card_h, card_top) = if landscape { (30.0, 48.0, 0.0, 64.0, 16.0) } else { (42.0, 64.0, 16.0, 68.0, 24.0) };
        let mut time = self.view.widget(cx, ids!(time_full));
        script_apply_eval!(cx, time, { height: #(time_h) margin.top: #(time_top) draw_text.text_style.font_size: #(time_size) });
        if let Some(mut t) = time.borrow_mut::<TabularLabel>() {
            t.set_align_x(cx, if landscape { 0.0 } else { 0.5 });
        }
        let mut card = self.view.widget(cx, ids!(next_alarm));
        script_apply_eval!(cx, card, { height: #(card_h) margin.top: #(card_top) });

        // Stopwatch: landscape puts the readout and its buttons left of the laps.
        if let Some(mut page) = self.view.view(cx, ids!(stopwatch_page)).borrow_mut() {
            if landscape {
                set_layout(&mut page, Flow::right(), 24.0, Align { x: 0.5, y: 0.0 });
            } else {
                set_layout(&mut page, Flow::Down, 0.0, Align { x: 0.0, y: 0.0 });
            }
        }
        self.landscape = landscape;
        self.page_w = page_w;
        self.sw_split = None;
        self.layout_stopwatch(cx);
        let (gap, readout_size, readout_h, buttons_top) = if landscape { (8.0, 42.0, 72.0, 16.0) } else { (56.0, 57.0, 96.0, 40.0) };
        let mut sw_gap = self.view.widget(cx, ids!(sw_gap));
        script_apply_eval!(cx, sw_gap, { height: #(gap) });
        let mut readout = self.view.widget(cx, ids!(sw_readout));
        script_apply_eval!(cx, readout, { height: #(readout_h) draw_text.text_style.font_size: #(readout_size) });
        let mut sw_buttons = self.view.widget(cx, ids!(sw_buttons));
        script_apply_eval!(cx, sw_buttons, { margin.top: #(buttons_top) });
        let laps_top = if landscape { 8.0 } else { 24.0 };
        let mut laps = self.view.widget(cx, ids!(laps));
        script_apply_eval!(cx, laps, { margin.top: #(laps_top) });

        // Timer setup: landscape puts the wheel left of the label, presets and Start.
        if let Some(mut page) = self.view.view(cx, ids!(setup)).borrow_mut() {
            if landscape {
                set_layout(&mut page, Flow::right(), 24.0, Align { x: 0.5, y: 0.0 });
            } else {
                set_layout(&mut page, Flow::Down, 0.0, Align { x: 0.5, y: 0.0 });
            }
        }
        // Two columns of at most 320 pt, 24 apart, sharing whatever is there.
        let setup_col = column_width(page_w, 24.0, 320.0);
        set_width(cx, self.view.widget(cx, ids!(setup_wheel)), landscape.then_some(setup_col));
        set_width(cx, self.view.widget(cx, ids!(setup_form)), landscape.then_some(setup_col));
        let (wheel_h, wheel_top, label_top, start_top) = if landscape { ((page_h - 16.0).clamp(140.0, 220.0), 8.0, 8.0, 12.0) } else { (220.0, 14.0, 18.0, 32.0) };
        let mut wheel = self.view.widget(cx, ids!(duration_wheel));
        script_apply_eval!(cx, wheel, { height: #(wheel_h) });
        if let Some(mut v) = self.view.view(cx, ids!(setup_wheel)).borrow_mut() {
            v.layout.padding = Inset { top: wheel_top, bottom: 0.0, left: 0.0, right: 0.0 };
        }
        let (label_h, presets_top, start_h) = if landscape { (48.0, 12.0, 56.0) } else { (52.0, 16.0, 64.0) };
        let mut label = self.view.widget(cx, ids!(timer_label));
        script_apply_eval!(cx, label, { height: #(label_h) margin.top: #(label_top) });
        let mut presets = self.view.widget(cx, ids!(presets));
        script_apply_eval!(cx, presets, { margin.top: #(presets_top) });
        let mut start = self.view.widget(cx, ids!(timer_start));
        script_apply_eval!(cx, start, { height: #(start_h) margin.top: #(start_top) });

        // The alarm sheet: its wheel gives way so Label stays on a short screen.
        let sheet_wheel = (size.y - 254.0).clamp(88.0, 220.0);
        let mut alarm_wheel = self.view.widget(cx, ids!(alarm_wheel));
        script_apply_eval!(cx, alarm_wheel, { height: #(sheet_wheel) });

        // Timer running: the ring, and landscape its controls beside it.
        if let Some(mut page) = self.view.view(cx, ids!(running)).borrow_mut() {
            if landscape {
                set_layout(&mut page, Flow::right(), 32.0, Align { x: 0.5, y: 0.5 });
            } else {
                set_layout(&mut page, Flow::Down, 0.0, Align { x: 0.5, y: 0.0 });
            }
        }
        let ring = if landscape { (page_h - 12.0).clamp(120.0, 200.0) } else { 308.0 };
        set_width(cx, self.view.widget(cx, ids!(run_controls)), landscape.then_some((page_w - ring - 32.0).min(320.0)));
        let ring_top = if landscape { 0.0 } else { 18.0 };
        let mut ring_w = self.view.widget(cx, ids!(ring));
        script_apply_eval!(cx, ring_w, { width: #(ring) height: #(ring) margin.top: #(ring_top) });
        if let Some(mut r) = ring_w.borrow_mut::<TimerRing>() {
            r.set_stroke(cx, if landscape { 4.0 } else { 6.0 });
        }
        let run_top = if landscape { 0.0 } else { 42.0 };
        let mut run_buttons = self.view.widget(cx, ids!(run_buttons));
        script_apply_eval!(cx, run_buttons, { margin.top: #(run_top) });
        // The tile: the dial centred at 154, enlarged to 162 at 178, or a
        // landscape strip that puts the digital face beside a small dial.
        let tile_landscape = size.y < 120.0 && size.x > size.y * 1.4;
        let small = if tile_landscape { (size.y - 20.0).clamp(40.0, 104.0) } else if size.x >= 176.0 && size.y >= 176.0 { 162.0 } else { (size.y - 24.0).clamp(52.0, 154.0) };
        let mut tile = self.view.widget(cx, ids!(face_tile));
        script_apply_eval!(cx, tile, { width: #(small) height: #(small) });
        let pad = if tile_landscape { 10.0 } else if self.compact { 6.0 } else { 16.0 };
        let row = self.compact && tile_landscape;
        if let Some(mut d) = self.view.view(cx, ids!(digital)).borrow_mut() {
            d.layout.padding = Inset { left: pad, right: pad, top: pad, bottom: pad };
            d.layout.align = Align { x: 0.0, y: if row || self.compact { 0.5 } else { 0.0 } };
        }
        let time_size = if tile_landscape { 21.0 } else if size.x < 150.0 { 27.0 } else { 34.5 };
        let mut time_tile = self.view.widget(cx, ids!(time_tile));
        script_apply_eval!(cx, time_tile, { draw_text.text_style.font_size: #(time_size) height: #(time_size * 1.7) });
    }

    /// Start on the first event or draw, whichever comes first: a window
    /// seats this view before its `Startup` event, a module host after
    /// `create` mints it — either way before anything else reaches it.
    fn ensure_started(&mut self, cx: &mut Cx) {
        if self.started {
            return;
        }
        self.started = true;
        if let Some(mut wheel) = self.view.widget(cx, ids!(duration_wheel)).borrow_mut::<TimeWheel>() {
            wheel.set_duration(cx, 300);
        }
        self.select_mode(cx, 0, false);
        self.refresh_alarm(cx);
        self.storage_status(cx);
        self.refresh_stopwatch(cx);
        self.refresh_countdown(cx);
    }

    fn handle_actions(&mut self, cx: &mut Cx, actions: &Actions) {
        if self.view.button(cx, ids!(storage_retry)).clicked(actions) {
            if let Some(storage) = self.storage.as_ref() {
                self.data.alarms.retry(|| storage.get(cx, "alarms"));
                self.data.tile.retry(|| storage.get(cx, "tile_face"));
                self.flush(cx);
                self.storage_status(cx);
            }
        }
        if self.view.text_input(cx, ids!(world_search)).changed(actions).is_some() {
            self.refresh_world(cx, now_secs());
        }
        if let Some(kind) = self.view.drop_down(cx, ids!(repeat)).changed(actions) {
            self.repeat_controls(cx, kind);
        }
        if self.sheet_open && self.view.drop_down(cx, ids!(repeat)).selected_item() == 4 {
            for (day, id) in day_buttons().into_iter().enumerate() {
                if self.view.button(cx, id).clicked(actions) {
                    self.edit_days ^= 1 << day;
                    self.repeat_controls(cx, 4);
                }
            }
        }
        let tabs_uid = self.view.widget(cx, ids!(tabs)).widget_uid();
        for action in actions.filter_widget_actions_cast::<PhoneTabsAction>(tabs_uid) {
            if let PhoneTabsAction::Selected(index) = action {
                self.select_mode(cx, index, false);
            }
        }
        if self.view.button(cx, ids!(more_action)).clicked(actions) {
            self.set_menu(cx, true);
        }
        if self.view.button(cx, ids!(tile_face_action)).clicked(actions) {
            self.toggle_tile_face(cx);
            self.set_menu(cx, false);
        }
        if self.view.view(cx, ids!(menu_scrim)).finger_down(actions).is_some() {
            self.set_menu(cx, false);
        }
        // A press taken away (a list or the host took the finger) is no tap.
        if self.view.view(cx, ids!(next_alarm)).finger_up(actions).is_some_and(|e| !e.cancelled) {
            self.select_mode(cx, 1, true);
        }
        if self.view.button(cx, ids!(alarm_add)).clicked(actions) {
            self.open_editor(cx, None);
        }
        if self.view.button(cx, ids!(alarm_cancel)).clicked(actions) {
            self.set_sheet(cx, false);
        }
        if self.view.button(cx, ids!(alarm_save)).clicked(actions) {
            self.save_alarm(cx);
        }
        if self.view.view(cx, ids!(scrim)).finger_down(actions).is_some() {
            self.set_sheet(cx, false);
        }
        let list_uid = self.view.widget(cx, ids!(alarm_list)).widget_uid();
        for action in actions.filter_widget_actions_cast::<AlarmListAction>(list_uid) {
            if !self.data.alarms.ready { continue; }
            match action {
                AlarmListAction::Edit(id) => self.open_editor(cx, Some(id)),
                AlarmListAction::Toggle(id) => {
                    let now = now_secs();
                    self.data.alarm.toggle(id, now);
                    self.alarms_modified(cx, now);
                }
                AlarmListAction::Remove(id) => {
                    self.data.alarm.remove(id);
                    self.alarms_modified(cx, now_secs());
                }
                AlarmListAction::Add => self.open_editor(cx, None),
                AlarmListAction::None => {}
            }
        }
        let primary = self.view.button(cx, ids!(modal_primary)).clicked(actions);
        if primary || self.view.button(cx, ids!(modal_secondary)).clicked(actions) {
            let now = now_secs();
            match self.data.alarm.dismiss(primary, now) {
                Some(Alert::Alarm(_)) => self.alarms_modified(cx, now),
                Some(Alert::Timer) => {
                    if primary {
                        self.countdown.start(self.countdown.preset);
                    } else {
                        self.countdown.cancel();
                    }
                    self.refresh_modal(cx);
                    self.refresh_countdown(cx);
                }
                None => {}
            }
            return;
        }
        // The stopwatch.
        if self.view.button(cx, ids!(sw_right)).clicked(actions) {
            self.stopwatch.toggle();
            self.rearm(cx);
            self.refresh_stopwatch(cx);
        }
        if self.view.button(cx, ids!(sw_left)).clicked(actions) {
            if self.stopwatch.running() {
                self.stopwatch.lap();
            } else {
                self.stopwatch.reset();
                self.rearm(cx);
            }
            self.refresh_stopwatch(cx);
        }
        // The timer.
        let wheel = self.view.widget(cx, ids!(duration_wheel));
        for action in actions.filter_widget_actions_cast::<WheelAction>(wheel.widget_uid()) {
            if let WheelAction::Duration(seconds) = action {
                self.view.button(cx, ids!(timer_start)).set_enabled(cx, seconds > 0);
            }
        }
        for (id, seconds) in [(ids!(preset_1), PRESETS[0]), (ids!(preset_5), PRESETS[1]), (ids!(preset_15), PRESETS[2])] {
            if self.view.button(cx, id).clicked(actions) {
                if let Some(mut wheel) = self.view.widget(cx, ids!(duration_wheel)).borrow_mut::<TimeWheel>() {
                    wheel.set_duration(cx, seconds as u64);
                }
                self.refresh_countdown(cx);
            }
        }
        if self.view.button(cx, ids!(timer_start)).clicked(actions) {
            let duration = self.view.widget(cx, ids!(duration_wheel)).borrow::<TimeWheel>().map(|w| w.duration()).unwrap_or(0);
            if duration > 0 {
                self.countdown.label = self.view.text_input(cx, ids!(timer_label)).text();
                self.countdown.start(duration as f64);
                self.refresh_countdown(cx);
            }
        }
        if self.view.button(cx, ids!(timer_pause)).clicked(actions) {
            self.settle_timer(cx, true);
        }
        if self.view.button(cx, ids!(timer_reset)).clicked(actions) {
            self.countdown.reset();
            self.refresh_countdown(cx);
        }
        if self.view.button(cx, ids!(timer_cancel)).clicked(actions) {
            self.countdown.cancel();
            self.refresh_modal(cx);
            self.refresh_countdown(cx);
        }
    }
}

impl Widget for ClockView {
    fn handle_event(&mut self, cx: &mut Cx, event: &Event, scope: &mut Scope) {
        self.ensure_started(cx);
        if let Event::Storage(responses) = event {
            self.on_storage(cx, responses);
        }
        if let Event::AudioDevices(devices) = event {
            self.output_devices = devices.default_output();
            // An open output follows the default device when it changes.
            if self.output_open {
                cx.use_audio_outputs(&self.output_devices);
            }
        }
        if matches!(event, Event::LiveEdit) {
            self.select_mode(cx, self.mode, false);
            self.refresh_clock(cx, true);
            self.refresh_alarm(cx);
        }
        if matches!(event, Event::Pause | Event::Background) {
            self.paused = true;
            self.rearm(cx);
        }
        if matches!(event, Event::Resume | Event::Foreground | Event::WindowGotFocus(_)) {
            self.paused = false;
            self.wake(cx);
        } else if self.tick.as_ref().is_some_and(|t| t.is_event(event).is_some()) {
            self.tick = None;
            self.wake(cx);
        }
        if self.fast.as_ref().is_some_and(|t| t.is_event(event).is_some()) {
            match self.mode {
                2 => self.draw_elapsed(cx),
                3 => {
                    self.settle_timer(cx, false);
                    self.draw_remaining(cx);
                }
                _ => {}
            }
        }
        if self.sheet_frame.is_event(event).is_some() {
            self.step_sheet(cx);
        }
        if let Event::BackPressed { .. } = event {
            if self.sheet_open && event.back_pressed() {
                self.set_sheet(cx, false);
                return;
            }
            if self.menu_open(cx) && event.back_pressed() {
                self.set_menu(cx, false);
                return;
            }
        }
        if let Event::Actions(actions) = event {
            self.handle_actions(cx, actions);
        }
        // The sheet and the modal capture input above the content: while
        // one is up, the pages behind never see a press.
        let modal_up = self.data.alarm.active().is_some() || self.sheet_open || self.sheet_pos > 0.0;
        let input = matches!(event, Event::MouseDown(_) | Event::MouseUp(_) | Event::MouseMove(_) | Event::TouchUpdate(_) | Event::Scroll(_));
        if modal_up && input {
            let layer = if self.data.alarm.active().is_some() { ids!(modal) } else { ids!(sheet_layer) };
            self.view.widget(cx, layer).handle_event(cx, event, scope);
        } else if self.menu_open(cx) && input {
            // The open menu takes every press: an item, or anywhere else to dismiss.
            self.view.widget(cx, ids!(menu_layer)).handle_event(cx, event, scope);
        } else {
            self.view.handle_event(cx, event, scope);
        }
        // Opened from an activity on the tile: land on that activity's page.
        let face = self.face(cx);
        if face != self.last_face {
            self.last_face = face;
            self.wake(cx);
            // The full face was left behind while only the tile showed.
            self.refresh_clock(cx, true);
            self.refresh_tile(cx);
            if face == HostedViewMode::Full {
                match self.current_activity() {
                    Activity::AlarmRinging => self.select_mode(cx, 1, false),
                    Activity::TimerDone | Activity::TimerRunning => self.select_mode(cx, 3, false),
                    Activity::StopwatchRunning => self.select_mode(cx, 2, false),
                    Activity::Clock => {}
                }
            }
        }
    }

    fn draw_walk(&mut self, cx: &mut Cx2d, scope: &mut Scope, walk: Walk) -> DrawStep {
        self.ensure_started(cx);
        self.apply_secondary_ink(cx);
        let size = cx.turtle().rect().size;
        if size.x >= 1.0 && (size.x - self.last_size.x).abs() + (size.y - self.last_size.y).abs() > 0.5 {
            self.last_size = size;
            self.apply_sizing(cx, size);
        }
        self.view.draw_walk(cx, scope, walk)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use makepad_app_module::AppModule;
    use makepad_widgets::makepad_platform::storage::{StorageError, StorageOp};

    #[test]
    fn pause_exactly_on_expiry_alerts_once() {
        let mut cd = Countdown::default();
        cd.start(90.0);
        let deadline = cd.started.unwrap() + std::time::Duration::from_secs(90);
        assert!(cd.settle(deadline, true));
        assert!(cd.finished() && !cd.running());
        assert!(!cd.settle(deadline, false));
    }

    #[test]
    fn delayed_corrupt_and_failed_replies_cannot_replace_the_book() {
        let mut key = Stored { load: Some(StorageRequestId(1)), ..Default::default() };
        let mut response = StorageResponse {
            request_id: StorageRequestId(2), namespace: String::new(), op: StorageOp::Get,
            result: Ok(StorageResult::Value(None)),
        };
        assert!(key.loaded(&response, AlarmBook::decode).is_none());
        assert!(!key.ready);
        response.request_id = StorageRequestId(1);
        response.result = Ok(StorageResult::Value(Some(b"[] junk".to_vec())));
        assert!(key.loaded(&response, AlarmBook::decode).is_none());
        assert!(key.failed && !key.ready);
        key.dirty = true;
        key.submit(|| panic!("must not overwrite unreadable bytes"));
        key.retry(|| StorageRequestId(3));
        let mut book = AlarmBook::default();
        book.save(None, 7, 0, "Morning".into(), DAILY, 0);
        response.request_id = StorageRequestId(3);
        response.result = Ok(StorageResult::Value(Some(book.encode())));
        assert_eq!(key.loaded(&response, AlarmBook::decode).unwrap().specs(), book.specs());
        key.submit(|| StorageRequestId(4));
        key.dirty = true;
        key.submit(|| panic!("must wait for the in-flight write"));
        response.request_id = StorageRequestId(4);
        response.op = StorageOp::Set;
        response.result = Ok(StorageResult::Unit);
        key.acknowledged(&response);
        key.submit(|| StorageRequestId(5));
        assert!(key.pending());
        response.request_id = StorageRequestId(5);
        response.result = Err(StorageError::Io("full".into()));
        key.acknowledged(&response);
        assert!(key.failed && key.dirty);
        key.retry(|| panic!("a failed write must not reload the old book"));
        key.submit(|| StorageRequestId(6));
        assert_eq!(key.write, Some(StorageRequestId(6)));
    }

    #[test]
    fn hosted_close_forwards_the_newest_snapshot_and_retains_failed_writes() {
        let mut cx = Cx::new(Box::new(|_, _| {}));
        // Reject all writes before any worker touches disk.
        cx.set_storage_value_cap(0);
        let storage = cx.storage("clock.close");
        let mut data = ClockData::default();
        data.alarms = Stored { ready: true, dirty: true, write: Some(StorageRequestId(77)), ..Default::default() };
        data.alarm.save(None, 7, 0, "Latest".into(), DAILY, 0);
        crate::module::suspend(&mut cx, storage.clone(), data);
        let deliver = |cx: &mut Cx, id, result| {
            let event = Event::Storage(vec![StorageResponse {
                request_id: id, namespace: "clock.close".into(), op: StorageOp::Set, result,
            }]);
            for hook in cx.event_hooks.clone() { hook(cx, &event); }
        };
        deliver(&mut cx, StorageRequestId(77), Ok(StorageResult::Unit));
        let data = crate::module::resume(&mut cx, &storage).unwrap();
        let latest = data.alarms.write.unwrap();
        assert_ne!(latest, StorageRequestId(77));
        assert!(!data.alarms.dirty);
        crate::module::suspend(&mut cx, storage.clone(), data);
        deliver(&mut cx, latest, Err(StorageError::Io("full".into())));
        let data = crate::module::resume(&mut cx, &storage).unwrap();
        assert!(data.alarms.failed && data.alarms.dirty);
        assert_eq!(data.alarm.specs()[0].label, "Latest");
    }

    #[test]
    fn hidden_stopwatch_stops_fast_ticks_and_shutdown_silences_audio() {
        let mut cx = Cx::new(Box::new(|_, _| {}));
        cx.init_cx_os();
        let root = cx.with_vm(|vm| {
            makepad_widgets::script_mod(vm);
            crate::CLOCK_MODULE.register(vm);
            let value = script_eval!(vm, { use mod.widgets.* ClockView{} });
            let root = WidgetRef::script_from_value(vm, value);
            let errors = vm.take_errors();
            assert!(errors.is_empty(), "{errors:?}");
            root
        });
        let mut view = root.borrow_mut::<ClockView>().unwrap();
        view.ensure_started(&mut cx);
        view.stopwatch.toggle();
        view.select_mode(&mut cx, 2, false);
        assert!(view.fast.is_some());
        view.handle_event(&mut cx, &Event::Background, &mut Scope::empty());
        assert!(view.fast.is_none());
        view.handle_event(&mut cx, &Event::Foreground, &mut Scope::empty());
        assert!(view.fast.is_some());
        view.select_mode(&mut cx, 1, false);
        assert!(view.fast.is_none() && view.tick.is_none());
        view.countdown.start(120.0);
        view.rearm(&mut cx);
        assert!(view.fast.is_none() && view.tick.is_some());
        view.set_sheet(&mut cx, true);
        assert!(!view.widget(&cx, ids!(tabs_bar)).visible());
        view.set_sheet(&mut cx, false);
        assert!(view.widget(&cx, ids!(tabs_bar)).visible());
        view.alarm_signal.store(true, Ordering::Relaxed);
        view.shutdown(&mut cx);
        assert!(!view.alarm_signal.load(Ordering::Relaxed));
        assert!(view.tick.is_none() && view.fast.is_none() && !view.output_open);
    }

    #[test]
    fn readouts_format() {
        assert_eq!(stopwatch_text(0.0), "00:00.00");
        assert_eq!(stopwatch_text(61.257), "01:01.25");
        assert_eq!(stopwatch_text(3661.0), "1:01:01");
        assert_eq!(hh_mm_ss(300.0), "05:00");
        assert_eq!(hh_mm_ss(3661.0), "1:01:01");
        let now = 10 * 3600 + 20 * 60 + 30;
        assert_eq!(ends_text(now, 4.0 * 60.0, makepad_civil_time::utc), "Ends 10:24");
        assert_eq!(ends_text(86340, 120.0, makepad_civil_time::utc), "Ends Fri 00:01");
    }

    #[test]
    fn laps_are_durations_not_splits_and_the_current_lap_runs_on() {
        let mut sw = Stopwatch::default();
        assert_eq!(sw.current_lap(), None, "nothing to show before a start");
        sw.base = 10.0;
        sw.record(4.0);
        sw.record(10.0);
        assert_eq!(sw.laps(), vec![4.0, 6.0]);
        sw.base = 12.5;
        assert_eq!(sw.current_lap(), Some(2.5));
        sw.reset();
        assert!(sw.laps().is_empty() && sw.elapsed() == 0.0);
    }

    #[test]
    fn the_timer_starts_from_a_duration_pauses_resets_and_cancels() {
        let mut cd = Countdown::default();
        assert!(!cd.active());
        cd.start(90.0);
        assert!(cd.running() && cd.active());
        assert!(cd.fraction() > 0.99);
        assert!(!cd.settle(Instant::now(), true));
        assert!(!cd.running() && cd.active(), "paused mid-way still counts as set");
        cd.reset();
        assert_eq!(cd.remaining(), 90.0);
        assert!(cd.active() && !cd.running());
        cd.cancel();
        assert!(!cd.active());
        cd.start(0.0);
        assert!(!cd.running() && !cd.finished(), "a zero duration never starts or reports done");
    }

    #[test]
    fn landscape_timer_columns_fit_from_the_breakpoint_up() {
        for width in [650.0, 700.0, 892.0, 1400.0] {
            let page_w = width - 32.0;
            let col = column_width(page_w, 24.0, 320.0);
            assert!(col * 2.0 + 24.0 <= page_w + 1e-9, "{width}: {col}");
        }
        assert_eq!(column_width(892.0 - 32.0, 24.0, 320.0), 320.0);
        assert_eq!(column_width(650.0 - 32.0, 24.0, 320.0), 297.0);
    }

    #[test]
    fn the_tile_activity_follows_the_priority_order() {
        assert_eq!(activity(true, true, true, true), Activity::AlarmRinging);
        assert_eq!(activity(false, true, true, true), Activity::TimerDone);
        assert_eq!(activity(false, false, true, true), Activity::TimerRunning);
        assert_eq!(activity(false, false, false, true), Activity::StopwatchRunning);
        assert_eq!(activity(false, false, false, false), Activity::Clock);
    }
}
