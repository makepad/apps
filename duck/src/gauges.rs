//! The inspector's three pages of numbers: state, servos and sensors, drawn by one widget.
//!
//! Cost: a few rectangles and one or two texts for each row, only when the screen has a new
//! snapshot for it. The numbers are written into one string that is used again.
use crate::daemon::world::PADS;
use crate::link::TOF_ZONES;
use crate::types::{tof_is_usable, DuckSnapshot, DuckSource, Emotion, FallRecoveryBadge, OperatorStop, HISTORY, NO_POLICY};
use fab_microduck::behavior::{DuckMode, StopCause};
use fab_microduck::dynamixel::{hardware_error, ServoHealth};
use fab_microduck::SERVOS;
use makepad_widgets::*;
use std::fmt::{Arguments, Write};

script_mod! {
    use mod.prelude.widgets.*
    use mod.widgets.*

    mod.draw.DuckHorizon = mod.std.set_type_default() do #(DuckHorizon::script_shader(vm)){
        ..mod.draw.DrawQuad
        pixel: fn(){
            let half = self.rect_size.x * 0.5
            let p = (self.pos - vec2(0.5)) * self.rect_size
            let far = length(p)
            let edge = 1.0 - smoothstep(half - 1.5, half - 0.5, far)
            // Above the horizon where the head leans back.
            let s = sin(self.roll)
            let c = cos(self.roll)
            let across = c * p.y + s * p.x
            let along = c * p.x - s * p.y
            let level = -self.pitch * half * 1.2
            let sky = 1.0 - smoothstep(-0.7, 0.7, across - level)
            let line = 1.0 - smoothstep(0.5, 1.5, abs(across - level))
            let step = half * 0.21
            let rung = (1.0 - smoothstep(0.4, 1.1, abs(fract((across - level) / step + 0.5) - 0.5) * step)) * (1.0 - smoothstep(half * 0.22, half * 0.24, abs(along)))
            let wings = (1.0 - smoothstep(1.0, 2.0, abs(p.y))) * step(half * 0.35, abs(p.x)) * step(abs(p.x), half * 0.75)
            let ground = mix(vec3(0.23, 0.21, 0.19), vec3(0.16, 0.34, 0.42), sky)
            let marked = mix(ground, vec3(0.75, 0.82, 0.83), max(line, rung * 0.45))
            let color = mix(marked, vec3(0.98, 0.76, 0.36), wings)
            return vec4(color * edge, edge)
        }
    }

    mod.widgets.DuckGauges = set_type_default() do #(DuckGauges::register_widget(vm)){
        width: Fill
        height: Fit
        draw_ground +: {color: #x20292e}
        draw_rect +: {color: #xffffff}
        draw_horizon: mod.draw.DuckHorizon{}
        draw_text +: {color: #xc5d1d4 text_style: theme.font_regular{font_size: 10}}
        draw_head +: {color: #x95bcb9 text_style: theme.font_bold{font_size: 10}}
    }
}

#[derive(Script, ScriptHook)]
#[repr(C)]
pub struct DuckHorizon {
    #[deref] draw_super: DrawQuad,
    #[live] roll: f32,
    #[live] pitch: f32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Page {
    #[default]
    State,
    Servos,
    Sensors,
}

impl Page {
    pub const ALL: [Self; 3] = [Self::State, Self::Servos, Self::Sensors];

    fn height(self) -> f64 {
        match self {
            Self::State => ROW * (STATE_ROWS + 1.) + 26. * Emotion::ALL.len() as f64,
            Self::Servos => ROW * 5. + SERVO_ROW * SERVOS as f64,
            Self::Sensors => HEAT_TOP + CELL * 8. + 28. + 3. * PLOT,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub enum GaugesAction {
    #[default]
    None,
    /// The cable of the servo with this id was clicked.
    ToggleServo(u8),
}

const NAMES: [&str; SERVOS] = [
    "Left hip yaw", "Left hip roll", "Left hip pitch", "Left knee", "Left ankle", "Right hip yaw", "Right hip roll", "Right hip pitch",
    "Right knee", "Right ankle", "Neck pitch", "Head pitch", "Head yaw", "Head roll", "Beak",
];

const ROW: f64 = 22.;
const STATE_ROWS: f64 = 11.;
const SERVO_ROW: f64 = 40.;
/// The angle at a gauge's ends, rad.
const GAUGE_RAD: f64 = 1.8;
const HORIZON: f64 = 96.;
const HEAT_TOP: f64 = HORIZON + 3. * ROW + 14.;
const CELL: f64 = 26.;
const PLOT: f64 = 82.;

const fn ink(r: f32, g: f32, b: f32) -> Vec4f {
    Vec4f { x: r, y: g, z: b, w: 1. }
}
const TEXT: Vec4f = ink(0.77, 0.82, 0.83);
const QUIET: Vec4f = ink(0.58, 0.66, 0.68);
const BAD: Vec4f = ink(1., 0.50, 0.44);
const TRACK: Vec4f = ink(0.09, 0.13, 0.15);
const MARK: Vec4f = ink(0.30, 0.74, 0.70);
const GOAL: Vec4f = ink(0.94, 0.95, 0.93);

/// Roll and pitch (nose down is positive) of a w-first orientation, rad.
fn lean([w, x, y, z]: [f32; 4]) -> [f32; 2] {
    [(2. * (w * x + y * z)).atan2(1. - 2. * (x * x + y * y)), (2. * (w * y - z * x)).clamp(-1., 1.).asin()]
}

fn stop_words(s: &DuckSnapshot) -> &'static str {
    match (s.operator_stop, s.stop) {
        (OperatorStop::Unsent, _) => "robot not told yet",
        (OperatorStop::Unconfirmed, _) => "robot has not confirmed",
        (_, Some(StopCause::Requested)) => "requested",
        (_, Some(StopCause::Fell)) => "fell",
        (_, Some(StopCause::ServoLost)) => "servo lost",
        (_, Some(StopCause::ServoFault)) => "servo fault",
        (_, Some(StopCause::ImuLost)) => "imu lost",
        (_, Some(StopCause::PolicyFailed)) => "policy failed",
        // A robot does not say why.
        (_, None) if s.mode == DuckMode::EmergencyStop => "yes",
        (_, None) => "no",
    }
}

fn fault(servo: &ServoHealth) -> &'static str {
    match servo.hw_error {
        _ if !servo.online => "No answer",
        0 => "",
        e if e & hardware_error::OVERHEATING != 0 => "Too hot",
        e if e & hardware_error::OVERLOAD != 0 => "Overload",
        e if e & hardware_error::INPUT_VOLTAGE != 0 => "Voltage",
        e if e & hardware_error::ELECTRICAL_SHOCK != 0 => "Electrical",
        _ => "Fault",
    }
}

#[derive(Script, ScriptHook, Widget)]
pub struct DuckGauges {
    #[uid] uid: WidgetUid,
    #[walk] walk: Walk,
    #[redraw] #[rust] area: Area,
    #[live] draw_ground: DrawColor,
    #[live] draw_rect: DrawColor,
    #[live] draw_horizon: DuckHorizon,
    #[live] draw_text: DrawText,
    #[live] draw_head: DrawText,
    #[rust(DuckSnapshot::new(DuckSource::Sim))] snapshot: DuckSnapshot,
    #[rust] page: Page,
    /// Where the pointer is, for the distance under it.
    #[rust] pointer: Option<Vec2d>,
    #[rust] words: String,
}

impl DuckGauges {
    pub fn show(&mut self, cx: &mut Cx, page: Page, snapshot: &DuckSnapshot) {
        if page != self.page || snapshot.step != self.snapshot.step || snapshot.source != self.snapshot.source {
            (self.page, self.snapshot) = (page, *snapshot);
            self.area.redraw(cx);
        }
    }

    fn rect(&mut self, cx: &mut Cx2d, pos: Vec2d, size: Vec2d, color: Vec4f) {
        self.draw_rect.color = color;
        self.draw_rect.draw_abs(cx, Rect { pos, size });
    }

    fn text(&mut self, cx: &mut Cx2d, pos: Vec2d, color: Vec4f, words: Arguments) {
        self.words.clear();
        let _ = self.words.write_fmt(words);
        self.draw_text.color = color;
        self.draw_text.draw_abs(cx, pos, &self.words);
    }

    /// A row with a name and its value; returns where the next one goes.
    fn fact(&mut self, cx: &mut Cx2d, at: Vec2d, name: &str, value: Arguments) -> Vec2d {
        self.text(cx, at, QUIET, format_args!("{name}"));
        self.text(cx, at + dvec2(122., 0.), TEXT, value);
        at + dvec2(0., ROW)
    }

    fn draw_state(&mut self, cx: &mut Cx2d, rect: Rect) {
        let s = self.snapshot;
        let mut at = rect.pos;
        if s.source == DuckSource::LiveLink && !s.connected {
            // What it last said is no longer known to be so.
            self.text(cx, at, QUIET, format_args!("No robot is connected."));
            return;
        }
        at = self.fact(cx, at, "Control loop", format_args!("{:.0} Hz", s.loop_hz));
        at = self.fact(cx, at, "Last step late by", format_args!("{:.0} µs", s.jitter_us));
        at = self.fact(cx, at, "Missed steps", format_args!("{}", s.missed_ticks));
        at = self.fact(cx, at, "Legs", format_args!("{}", s.mode.name()));
        at = self.fact(cx, at, "Stopped", format_args!("{}", stop_words(&s)));
        at = match s.recovery {
            FallRecoveryBadge::Armed => self.fact(cx, at, "Fall guard", format_args!("armed")),
            FallRecoveryBadge::Disarmed => self.fact(cx, at, "Fall guard", format_args!("off until it stands")),
            FallRecoveryBadge::Falling => self.fact(cx, at, "Fall guard", format_args!("falling, joints soft")),
            FallRecoveryBadge::Stopped => self.fact(cx, at, "Fall guard", format_args!("stopped")),
            FallRecoveryBadge::Limp => self.fact(cx, at, "Fall guard", format_args!("limp")),
            FallRecoveryBadge::PoseRamp => self.fact(cx, at, "Fall guard", format_args!("moving to the resting pose")),
            FallRecoveryBadge::StandUpRetry(n) => self.fact(cx, at, "Fall guard", format_args!("getting up, try {n}")),
            FallRecoveryBadge::Parked => self.fact(cx, at, "Fall guard", format_args!("parked, needs a hand")),
        };
        at = match (s.source, s.policy.active) {
            (DuckSource::LiveLink, _) => self.fact(cx, at, "Policy", format_args!("the robot's own")),
            (_, Some(file)) => self.fact(cx, at, "Policy", format_args!("{file}, {:.0} µs", s.policy.eval_us)),
            (_, None) => self.fact(cx, at, "Policy", format_args!("{NO_POLICY}")),
        };
        at = match s.skill {
            Some(skill) => self.fact(cx, at, "Skill", format_args!("{}", crate::skill_name(skill))),
            None => self.fact(cx, at, "Skill", format_args!("none")),
        };
        at = self.fact(cx, at, "In a hand", format_args!("{}", if s.picked_up { "yes" } else { "no" }));
        at = self.fact(cx, at, "Beak", format_args!("{:.0} % open", s.beak_open * 100.));
        at = match s.nfc_tag_id {
            0 => self.fact(cx, at, "Tag at the beak", format_args!("none")),
            id => self.fact(cx, at, "Tag at the beak", format_args!("{id}  {}", PADS.iter().find(|pad| pad.id == id).map_or("", |pad| pad.name))),
        };
        self.draw_head.draw_abs(cx, at + dvec2(0., 4.), "Emotion layers");
        at.y += ROW + 4.;
        let wide = rect.size.x - 122. - 44.;
        for emotion in Emotion::ALL {
            let weight = s.emotion_weights[emotion as usize].clamp(0., 1.);
            self.text(cx, at, QUIET, format_args!("{}", emotion.name()));
            self.rect(cx, at + dvec2(122., 3.), dvec2(wide, 8.), TRACK);
            self.rect(cx, at + dvec2(122., 3.), dvec2(wide * f64::from(weight), 8.), MARK);
            self.text(cx, at + dvec2(122. + wide + 8., 0.), TEXT, format_args!("{:.0} %", weight * 100.));
            at.y += 26.;
        }
    }

    fn draw_servos(&mut self, cx: &mut Cx2d, rect: Rect) {
        let bus = self.snapshot.bus_stats;
        let mut at = rect.pos;
        at = self.fact(cx, at, "Asked  /  answers", format_args!("{}  /  {}", bus.tx_packets, bus.rx_packets));
        at = self.fact(cx, at, "Asked again  /  lost", format_args!("{}  /  {}", bus.retries, bus.dropped));
        at = self.fact(cx, at, "Broken  /  too late", format_args!("{}  /  {}", bus.crc_errors, bus.timeouts));
        at = self.fact(cx, at, "Bus busy", format_args!("{:.0} %", bus.bus_load_pct));
        self.draw_head.draw_abs(cx, at + dvec2(0., 2.), "Angle, with a line at the goal");
        at.y += ROW;
        let sim = self.snapshot.source == DuckSource::Sim;
        let wide = rect.size.x - if sim { 60. } else { 0. };
        for (i, name) in NAMES.into_iter().enumerate() {
            let servo = self.snapshot.servo_health[i];
            let known = self.snapshot.connected || sim;
            let problem = if known { fault(&servo) } else { "" };
            self.text(cx, at, TEXT, format_args!("{}  {name}", i + 1));
            if !problem.is_empty() {
                self.text(cx, at + dvec2(122., 0.), BAD, format_args!("! {problem}"));
            } else if known {
                // Rounded first, so that nothing reads as -0.00.
                let torque = (servo.torque_nm * 100.).round() / 100. + 0.;
                self.text(cx, at + dvec2(114., 0.), QUIET, format_args!("{torque:.2} Nm"));
                // Zero is a servo that was not measured.
                match servo.temp_c {
                    0. => self.text(cx, at + dvec2(178., 0.), QUIET, format_args!("--")),
                    temp => self.text(cx, at + dvec2(178., 0.), QUIET, format_args!("{temp:.0} °C")),
                }
                // A robot that does not tell its servos' voltage sends none.
                if servo.voltage_v > 0. {
                    self.text(cx, at + dvec2(216., 0.), QUIET, format_args!("{:.1} V", servo.voltage_v));
                }
            }
            let place = |rad: f32| (0.5 + f64::from(rad) / GAUGE_RAD * 0.5).clamp(0., 1.) * (wide - 60.);
            let bar = at + dvec2(0., 18.);
            self.rect(cx, bar, dvec2(wide - 60., 7.), TRACK);
            if known {
                let (zero, angle) = (place(0.), place(servo.angle_rad));
                self.rect(cx, bar + dvec2(zero.min(angle), 0.), dvec2((angle - zero).abs().max(1.), 7.), if problem.is_empty() { MARK } else { BAD });
                self.rect(cx, bar + dvec2(place(servo.goal_rad) - 1., -2.), dvec2(2., 11.), GOAL);
                self.text(cx, bar + dvec2(wide - 52., -4.), TEXT, format_args!("{:.1}°", servo.angle_rad.to_degrees()));
            }
            if sim {
                let cable = Self::cable(rect, i);
                self.rect(cx, cable.pos, cable.size, ink(0.21, 0.27, 0.30));
                self.text(cx, cable.pos + dvec2(8., 5.), TEXT, format_args!("{}", if servo.online { "Unplug" } else { "Plug in" }));
            }
            at.y += SERVO_ROW;
        }
    }

    /// The button that pulls servo `i`'s cable.
    fn cable(rect: Rect, i: usize) -> Rect {
        Rect { pos: rect.pos + dvec2(rect.size.x - 54., ROW * 5. + SERVO_ROW * i as f64 + 2.), size: dvec2(54., 24.) }
    }

    fn cell(rect: Rect, zone: usize) -> Rect {
        Rect { pos: rect.pos + dvec2((zone % 8) as f64 * CELL, HEAT_TOP + (zone / 8) as f64 * CELL), size: dvec2(CELL - 2., CELL - 2.) }
    }

    fn draw_sensors(&mut self, cx: &mut Cx2d, rect: Rect) {
        for (i, (name, imu)) in [("Body", self.snapshot.body_imu), ("Head", self.snapshot.head_imu)].into_iter().enumerate() {
            let at = rect.pos + dvec2(i as f64 * rect.size.x * 0.5, 0.);
            self.draw_head.draw_abs(cx, at, name);
            let at = at + dvec2(0., ROW);
            if imu.orientation_us.is_none() {
                self.text(cx, at, QUIET, format_args!("No measurement"));
                continue;
            }
            let [roll, pitch] = lean(imu.quat_wxyz);
            (self.draw_horizon.roll, self.draw_horizon.pitch) = (roll, pitch);
            self.draw_horizon.draw_abs(cx, Rect { pos: at, size: dvec2(HORIZON, HORIZON) });
            self.text(cx, at + dvec2(0., HORIZON + 6.), TEXT, format_args!("Roll {:.1}°  Pitch {:.1}°", roll.to_degrees(), pitch.to_degrees()));
        }
        let head = rect.pos + dvec2(0., HEAT_TOP - ROW);
        self.draw_head.draw_abs(cx, head, "Distance, brighter is nearer");
        let mut under = None;
        for zone in 0..TOF_ZONES {
            let cell = Self::cell(rect, zone);
            let mm = self.snapshot.tof_dist_mm[zone];
            let usable = tof_is_usable(self.snapshot.tof_status[zone]);
            // One hue from the track's dark to bright, over the first 1.5 m.
            let near = if usable { 0.12 + 0.88 * (1. - f32::from(mm) / 1500.).clamp(0., 1.) } else { 0. };
            self.rect(cx, cell.pos, cell.size, TRACK + (ink(0.55, 0.96, 0.90) - TRACK) * near);
            if self.pointer.is_some_and(|p| cell.contains(p)) {
                under = Some((zone, usable, mm));
            }
        }
        let nearest = (0..TOF_ZONES).filter(|&zone| tof_is_usable(self.snapshot.tof_status[zone])).map(|zone| self.snapshot.tof_dist_mm[zone]).min();
        let foot = rect.pos + dvec2(0., HEAT_TOP + CELL * 8. + 4.);
        match (under, nearest) {
            (Some((zone, true, mm)), _) => self.text(cx, foot, TEXT, format_args!("Row {}, column {}: {mm} mm", zone / 8 + 1, zone % 8 + 1)),
            (Some((zone, false, _)), _) => self.text(cx, foot, TEXT, format_args!("Row {}, column {}: nothing measured", zone / 8 + 1, zone % 8 + 1)),
            (None, Some(mm)) => self.text(cx, foot, TEXT, format_args!("Nearest {mm} mm")),
            (None, None) => self.text(cx, foot, TEXT, format_args!("Nothing measured")),
        }

        let mut at = foot + dvec2(0., 28.);
        self.draw_head.draw_abs(cx, at, "Load on the feet");
        for (i, name) in ["Left", "Right"].into_iter().enumerate() {
            let load = self.snapshot.foot_loads[i];
            let row = at + dvec2(0., ROW * (i as f64 + 1.));
            let wide = rect.size.x - 50. - 56.;
            self.text(cx, row, QUIET, format_args!("{name}"));
            self.rect(cx, row + dvec2(50., 3.), dvec2(wide, 8.), TRACK);
            // The bar ends at 15 N: a step lands harder than the duck weighs.
            self.rect(cx, row + dvec2(50., 3.), dvec2(wide * (load / 15.).clamp(0., 1.), 8.), MARK);
            self.text(cx, row + dvec2(58. + wide, 0.), TEXT, format_args!("{load:.1} N"));
        }
        at.y += PLOT;
        self.draw_line(cx, at, rect.size.x, "Body's lean, last 2.6 s", |s| &s.obs_ring);
        at.y += PLOT;
        self.draw_line(cx, at, rect.size.x, "Goals from the resting pose, last 2.6 s", |s| &s.action_ring);
    }

    /// The history as columns under their value, each with its own scale from 0.
    fn draw_line(&mut self, cx: &mut Cx2d, at: Vec2d, width: f64, name: &str, ring: fn(&DuckSnapshot) -> &[f32; HISTORY]) {
        const HIGH: f64 = 40.;
        let start = usize::from(self.snapshot.ring_start);
        let values = *ring(&self.snapshot);
        let now = values[(start + HISTORY - 1) % HISTORY];
        // At least 5 degrees, so that noise stays small.
        let top = values.iter().fold(5f32.to_radians(), |top, v| top.max(v.abs()));
        self.draw_head.draw_abs(cx, at, name);
        self.text(cx, at + dvec2(width - 44., 0.), TEXT, format_args!("{:.1}°", now.to_degrees()));
        let floor = at + dvec2(0., ROW + HIGH);
        self.rect(cx, floor - dvec2(0., HIGH), dvec2(width, HIGH), TRACK);
        let step = width / HISTORY as f64;
        let mut before = None;
        for i in 0..HISTORY {
            let y = f64::from(values[(start + i) % HISTORY].abs() / top) * (HIGH - 3.);
            // A line two pixels thick: each column reaches to the one before it.
            let last = before.replace(y).unwrap_or(y);
            self.rect(cx, floor + dvec2(i as f64 * step, -y.max(last) - 2.), dvec2(step, (y - last).abs() + 2.), MARK);
        }
        self.text(cx, floor - dvec2(-4., HIGH - 2.), QUIET, format_args!("{:.0}°", top.to_degrees()));
    }
}

impl Widget for DuckGauges {
    fn draw_walk(&mut self, cx: &mut Cx2d, _scope: &mut Scope, walk: Walk) -> DrawStep {
        let rect = cx.walk_turtle(Walk { height: Size::Fixed(self.page.height()), ..walk });
        self.draw_ground.draw_abs(cx, rect);
        self.area = self.draw_ground.area();
        match self.page {
            Page::State => self.draw_state(cx, rect),
            Page::Servos => self.draw_servos(cx, rect),
            Page::Sensors => self.draw_sensors(cx, rect),
        }
        DrawStep::done()
    }

    fn handle_event(&mut self, cx: &mut Cx, event: &Event, _scope: &mut Scope) {
        let hit = event.hits(cx, self.area);
        let rect = self.area.rect(cx);
        let sim = self.snapshot.source == DuckSource::Sim;
        let cable = |at: Vec2d| (0..SERVOS).find(|&i| self.page == Page::Servos && sim && Self::cable(rect, i).contains(at));
        match hit {
            Hit::FingerHoverIn(e) | Hit::FingerHoverOver(e) => {
                cx.set_cursor(if cable(e.abs).is_some() { MouseCursor::Hand } else { MouseCursor::Default });
                self.pointer = Some(e.abs);
                if self.page == Page::Sensors {
                    self.area.redraw(cx);
                }
            }
            Hit::FingerHoverOut(_) => {
                self.pointer = None;
                self.area.redraw(cx);
            }
            Hit::FingerUp(e) if e.was_tap() => {
                if let Some(i) = cable(e.abs) {
                    cx.widget_action(self.uid, GaugesAction::ToggleServo(i as u8 + 1));
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lean_tells_roll_from_pitch() {
        let (s, c) = 0.15f32.sin_cos();
        for (quat, roll, pitch) in [([c, s, 0., 0.], 0.3, 0.), ([c, 0., s, 0.], 0., 0.3), ([c, 0., 0., s], 0., 0.)] {
            let [r, p] = lean(quat);
            assert!((r - roll).abs() < 1e-5 && (p - pitch).abs() < 1e-5, "{quat:?}: {r} {p}");
        }
    }

    #[test]
    fn a_stopped_duck_never_reads_as_not_stopped() {
        let mut s = DuckSnapshot::new(DuckSource::LiveLink);
        assert_eq!(stop_words(&s), "no");
        s.mode = DuckMode::EmergencyStop;
        assert_eq!(stop_words(&s), "yes");
        s.stop = Some(StopCause::Requested);
        assert_eq!(stop_words(&s), "requested");
        s.operator_stop = OperatorStop::Unsent;
        assert_eq!(stop_words(&s), "robot not told yet");
    }
}
