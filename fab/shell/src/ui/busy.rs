//! `FabBusyLine`: one job of the process's job board (`makepad_jobs`) in a panel's own fixed
//! slot. While the job runs it shows what the job is doing in words (its stage: the panel says
//! whose job it is), how far it has got (a bar, where the work can be counted), how long it has
//! run, and a Cancel. When the job is idle the slot shows the panel's last result line, with that panel's tooltip, and an optional action
//! button ("Refine"). The caption's job strip reads the same board, so the job shows in both
//! places without being reported twice. The height never changes, so a job starting or ending
//! moves nothing else in the panel.
//!
//! Main-loop cost: on `Event::Signal` it compares the board's sequence number, and only redraws
//! when that number moved. While a job runs, a one-second timer updates the elapsed time.

use crate::api::AppState;
use crate::print::SliceStatus;
use makepad_widgets_core::jobs::{board, JobEnd, JobId};
use makepad_widgets_core::job_strip::job_time;
use makepad_widgets_core::tip::TipWidgetRefExt;
use makepad_widgets_core::*;

script_mod! {
    use mod.prelude.widgets_internal.*
    use mod.prelude.fab.*
    use mod.widgets.*
    use mod.math.*
    use mod.shader.*
    use mod.draw

    // Spinning arc with dark halo, drawn beside the mouse cursor while Fab is processing.
    mod.draw.DrawCursorSpinner = mod.std.set_type_default() do #(DrawCursorSpinner::script_shader(vm)){
        ..mod.draw.DrawQuad
        color: fab.color_accent
        phase: 0.0
        pixel: fn() {
            let sdf = Sdf2d.viewport(self.pos * self.rect_size)
            let c = self.rect_size * 0.5
            let stroke = 2.0
            let radius = min(c.x, c.y) - stroke * 0.5 - 2.0
            // Subtle dark halo keeps the spinner crisp over bright solids and dark grid alike.
            sdf.circle(c.x, c.y, radius + stroke * 0.5 + 1.5)
            sdf.fill(vec4(0.04, 0.05, 0.07, 0.72))
            sdf.circle(c.x, c.y, radius)
            sdf.stroke(vec4(1.0, 1.0, 1.0, 0.18), stroke * 0.65)
            let rotation = self.phase * 1.25 * TAU
            let cycle = fract(self.phase * 0.625)
            let expand = clamp(cycle / 0.55, 0.0, 1.0)
            let contract = clamp((cycle - 0.55) / 0.45, 0.0, 1.0)
            let gap = mix(0.16, 0.86, expand * (1.0 - contract)) * TAU
            sdf.arc_round_caps(c.x, c.y, radius, rotation, rotation + TAU - gap, stroke)
            sdf.fill(self.color)
            return sdf.result
        }
    }

    mod.widgets.FabCursorSpinnerBase = #(FabCursorSpinner::register_widget(vm))
    mod.widgets.FabCursorSpinner = set_type_default() do mod.widgets.FabCursorSpinnerBase{
        width: Fill
        height: Fill
        draw_spinner: mod.draw.DrawCursorSpinner{ color: fab.color_accent }
    }

    mod.widgets.FabBusyLineBase = #(FabBusyLine::register_widget(vm))
    mod.widgets.FabBusyLine = set_type_default() do mod.widgets.FabBusyLineBase{
        width: Fill
        height: 30
        flow: Down
        spacing: 5
        head := View{
            width: Fill
            height: 20
            flow: Right
            spacing: 6
            align: Align{y: 0.5}
            // the idle line's tip can run to several lines (how a result was made)
            tip := mod.widgets.FabTip{
                width: Fill
                wrap_width: 360.
                text: ""
                // it reports the pointer over it, so its tip shows on hover
                words := mod.widgets.FabLabel{ width: Fill text: "" max_lines: 1 text_overflow: TextOverflow.Ellipsis hover_actions_enabled: true }
            }
            elapsed := mod.widgets.FabLabelDim{ width: Fit text: "" }
            act := mod.widgets.FabButton{ text: "" height: 20 visible: false }
        }
        bar := mod.widgets.FabProgress{ width: Fill height: 4 visible: false }
    }
}

/// What a press on the line asks of its panel.
#[derive(Clone, Debug, Default)]
pub enum BusyLineAction {
    #[default]
    None,
    /// The idle line's action button.
    Act,
}

#[derive(Script, ScriptHook, Widget)]
pub struct FabBusyLine {
    #[deref]
    view: View,
    /// The job shown while it runs, and what shows otherwise.
    #[rust]
    job: Option<JobId>,
    #[rust]
    idle: String,
    #[rust]
    tip: String,
    #[rust]
    action: Option<String>,
    #[rust]
    seen_seq: u64,
    #[rust]
    tick: Timer,
}

impl FabBusyLine {
    /// The job running now, if `job` is on the board and running.
    fn running(&self) -> Option<makepad_widgets_core::jobs::JobSnapshot> {
        self.job.and_then(|id| board().get(id)).filter(|j| j.end.is_running())
    }
}

impl Widget for FabBusyLine {
    fn handle_event(&mut self, cx: &mut Cx, event: &Event, scope: &mut Scope) {
        if self.tick.is_event(event).is_some() {
            self.tick = Timer::empty();
            self.view.redraw(cx);
        }
        if let Event::Signal = event {
            let seq = board().seq();
            if seq != self.seen_seq {
                self.seen_seq = seq;
                self.view.redraw(cx);
            }
        }
        self.view.handle_event(cx, event, scope);
        let Event::Actions(actions) = event else { return };
        if self.view.button(cx, ids!(act)).clicked(actions) {
            match self.running() {
                Some(j) => {
                    board().cancel(j.id);
                }
                None => cx.widget_action(self.widget_uid(), BusyLineAction::Act),
            }
        }
    }

    fn draw_walk(&mut self, cx: &mut Cx2d, scope: &mut Scope, walk: Walk) -> DrawStep {
        let running = self.running();
        let (words, elapsed, act, fraction) = match &running {
            Some(j) => {
                let words = match (&j.end, j.cancelling) {
                    (JobEnd::Running, true) => "Cancelling...".to_string(),
                    // the panel says whose job it is: its stage in words, else its title
                    _ => {
                        let stage = j.stage_words();
                        let mut c = stage.chars();
                        match c.next() {
                            Some(first) => first.to_uppercase().chain(c).collect(),
                            None => j.title.clone(),
                        }
                    }
                };
                // tick the elapsed time while it runs
                if self.tick.is_empty() {
                    self.tick = cx.start_timeout(1.0);
                }
                (words, job_time(j.elapsed(makepad_widgets_core::jobs::now())), Some("Cancel".to_string()), j.fraction)
            }
            None => (self.idle.clone(), String::new(), self.action.clone(), None),
        };
        self.view.label(cx, ids!(words)).set_text(cx, &words);
        self.view.label(cx, ids!(elapsed)).set_text(cx, &elapsed);
        self.view.widget(cx, ids!(head)).tip(cx, ids!(tip)).set_text(cx, if running.is_some() { "" } else { &self.tip });
        let button = self.view.button(cx, ids!(act));
        button.set_visible(cx, act.is_some());
        if let Some(a) = &act {
            button.set_text(cx, a);
        }
        let bar = self.view.view(cx, ids!(bar));
        bar.set_visible(cx, fraction.is_some());
        if let Some(f) = fraction {
            crate::ui::widgets::set_progress(cx, &bar, f as f32);
        }
        self.view.draw_walk(cx, scope, walk)
    }
}

impl FabBusyLineRef {
    /// Show `job` while it runs, else `idle` (its tooltip `tip`, and a button labelled
    /// `action` that sends [`BusyLineAction::Act`]).
    pub fn set(&self, cx: &mut Cx, job: Option<JobId>, idle: &str, tip: &str, action: Option<&str>) {
        let Some(mut inner) = self.borrow_mut() else { return };
        let action = action.map(str::to_string);
        if inner.job != job || inner.idle != idle || inner.tip != tip || inner.action != action {
            inner.job = job;
            inner.idle = idle.to_string();
            inner.tip = tip.to_string();
            inner.action = action;
            inner.view.redraw(cx);
        }
    }

    /// The idle line's action button was pressed.
    pub fn acted(&self, actions: &Actions) -> bool {
        matches!(actions.find_widget_action(self.widget_uid()).map(|a| a.cast()), Some(BusyLineAction::Act))
    }
}

/// Grace delay before the cursor spinner shows so sub-frame micro-rebuilds never flash.
const CURSOR_SPINNER_DELAY: f64 = 0.08;
const CURSOR_SPINNER_SIZE: f64 = 18.0;
const CURSOR_SPINNER_OFFSET: DVec2 = DVec2 { x: 14.0, y: 14.0 };

#[derive(Script, ScriptHook, Debug)]
#[repr(C)]
pub struct DrawCursorSpinner {
    #[deref]
    draw_super: DrawQuad,
    #[live]
    pub color: Vec4f,
    #[live(0.0)]
    pub phase: f32,
}

/// Floating processing spinner drawn beside the mouse cursor whenever background work
/// (model rebuilds, meshing, slicing, printability checks, or any running job on the board)
/// is active. Captures no events, draws in its own popup overlay draw list, and pumps zero
/// frames while idle.
#[derive(Script, WidgetRef, WidgetRegister)]
pub struct FabCursorSpinner {
    #[uid]
    uid: WidgetUid,
    #[walk]
    walk: Walk,
    #[live]
    draw_spinner: DrawCursorSpinner,
    #[rust]
    draw_list: Option<DrawList2d>,
    #[rust]
    area: Area,
    #[rust]
    cursor: Option<(WindowId, DVec2)>,
    #[rust]
    seen_seq: u64,
    #[rust]
    jobs_running: bool,
    #[rust]
    busy_since: Option<f64>,
    #[rust]
    delay: Timer,
    #[rust]
    next_frame: NextFrame,
    #[rust]
    was_shown: bool,
}

impl ScriptHook for FabCursorSpinner {
    fn on_after_new(&mut self, vm: &mut ScriptVm) {
        self.draw_list = Some(DrawList2d::script_new(vm));
    }
}

impl FabCursorSpinner {
    fn refresh_jobs(&mut self) -> bool {
        let seq = board().seq();
        if seq != self.seen_seq {
            self.seen_seq = seq;
            self.jobs_running = board().snapshot().iter().any(|j| j.end.is_running());
        }
        self.jobs_running
    }

    fn is_busy(&mut self, state: Option<&AppState>) -> bool {
        let jobs = self.refresh_jobs();
        let app = state.is_some_and(|s| {
            s.params.rebuilding.is_some()
                || matches!(s.print.status, SliceStatus::Running { .. })
                || s.print.streamed.as_ref().and_then(|st| st.checking()).is_some()
        });
        jobs || app
    }

    fn redraw_layer(&mut self, cx: &mut Cx) {
        if let Some(draw_list) = &self.draw_list {
            draw_list.redraw(cx);
        }
        self.area.redraw(cx);
    }
}

impl WidgetNode for FabCursorSpinner {
    fn widget_uid(&self) -> WidgetUid { self.uid }
    fn walk(&mut self, _cx: &mut Cx) -> Walk { self.walk }
    fn area(&self) -> Area { self.area }
    fn redraw(&mut self, cx: &mut Cx) { self.redraw_layer(cx); }
}

impl Widget for FabCursorSpinner {
    fn handle_event(&mut self, cx: &mut Cx, event: &Event, scope: &mut Scope) {
        match event {
            Event::MouseMove(e) => {
                let next = Some((e.window_id, e.abs));
                let moved = self.cursor != next;
                self.cursor = next;
                if self.was_shown && moved {
                    self.redraw_layer(cx);
                }
            }
            Event::MouseDown(e) => {
                self.cursor = Some((e.window_id, e.abs));
            }
            Event::MouseUp(e) => {
                self.cursor = Some((e.window_id, e.abs));
            }
            Event::MouseLeave(_) | Event::WindowLostFocus(_) | Event::Pause | Event::Background => {
                if self.cursor.take().is_some() && self.was_shown {
                    self.redraw_layer(cx);
                }
            }
            _ => {}
        }
        if self.delay.is_event(event).is_some() {
            self.delay = Timer::empty();
            self.redraw_layer(cx);
        }
        if self.next_frame.is_event(event).is_some() {
            self.redraw_layer(cx);
        }
        if matches!(event, Event::Draw(_)) {
            return;
        }
        let busy = self.is_busy(scope.data.get::<AppState>());
        if busy {
            if self.busy_since.is_none() {
                self.busy_since = Some(Cx::time_now());
                self.delay = cx.start_timeout(CURSOR_SPINNER_DELAY);
            }
        } else if self.busy_since.take().is_some() || self.was_shown {
            if !self.delay.is_empty() {
                cx.stop_timer(std::mem::take(&mut self.delay));
            }
            self.next_frame = NextFrame::default();
            self.redraw_layer(cx);
        }
    }

    fn draw_walk(&mut self, cx: &mut Cx2d, scope: &mut Scope, walk: Walk) -> DrawStep {
        cx.begin_turtle(walk, Layout::default());
        cx.end_turtle_with_area(&mut self.area);
        let busy = self.is_busy(scope.data.get::<AppState>());
        let now = Cx::time_now();
        if busy {
            if self.busy_since.is_none() {
                self.busy_since = Some(now);
                self.delay = cx.start_timeout(CURSOR_SPINNER_DELAY);
            }
        } else {
            self.busy_since = None;
            if !self.delay.is_empty() {
                cx.stop_timer(std::mem::take(&mut self.delay));
            }
        }
        let cursor_here = self
            .cursor
            .filter(|(window, _)| Some(*window) == cx.get_current_window_id())
            .map(|(_, pos)| pos);
        let show = busy
            && cursor_here.is_some()
            && self.busy_since.is_some_and(|t| now - t >= CURSOR_SPINNER_DELAY);
        if show {
            if let (Some(cur), Some(draw_list)) = (cursor_here, self.draw_list.as_mut()) {
                draw_list.begin_popup_overlay(cx);
                let pass = cx.current_pass_size();
                cx.begin_root_turtle(pass, Layout::flow_down());
                let max_x = (pass.x - CURSOR_SPINNER_SIZE - 2.0).max(2.0);
                let max_y = (pass.y - CURSOR_SPINNER_SIZE - 2.0).max(2.0);
                let x = (cur.x + CURSOR_SPINNER_OFFSET.x).clamp(2.0, max_x);
                let y = (cur.y + CURSOR_SPINNER_OFFSET.y).clamp(2.0, max_y);
                self.draw_spinner.phase = (now % 1000.0) as f32;
                self.draw_spinner.draw_abs(
                    cx,
                    Rect {
                        pos: dvec2(x, y),
                        size: dvec2(CURSOR_SPINNER_SIZE, CURSOR_SPINNER_SIZE),
                    },
                );
                cx.end_pass_sized_turtle();
                draw_list.end(cx);
                self.next_frame = cx.new_next_frame();
            }
        } else {
            self.next_frame = NextFrame::default();
        }
        self.was_shown = show;
        DrawStep::done()
    }
}
