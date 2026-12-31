//! The inspector's pages of numbers, drawn by one widget: the status, which shows the policies, what
//! the duck senses and shows, the drive, the vitals and every joint at once, and the sensors.
//!
//! DOD budget: one draw for each snapshot shown (12 a second), about 270 texts and 180 rectangles for
//! the status page. The numbers are written into one string that is used again: no allocation here. The
//! text engine lays out a text it has not seen lately, and allocates for that.
//! What is shown is one `Copy` snapshot of at most 8 KB.
use crate::daemon::tof::HEAD_LINK;
use crate::daemon::world::PADS;
use crate::link::{POLICY_SLOTS, TOF_ZONES};
use crate::types::{tof_is_usable, DuckSnapshot, DuckSource, Emotion, FallRecoveryBadge, OperatorStop, HISTORY, JOINT_NAMES};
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
        draw_pill +: {
            color: #xffffff
            pixel: fn(){
                let sdf = Sdf2d.viewport(self.pos * self.rect_size)
                // Its radius comes out twice as large: the ends are half circles.
                sdf.box(0.0, 0.0, self.rect_size.x, self.rect_size.y, self.rect_size.y * 0.25)
                sdf.fill(self.color)
                return sdf.result
            }
        }
        draw_horizon: mod.draw.DuckHorizon{}
        draw_text +: {color: #xc5d1d4 text_style: theme.font_regular{font_size: 10}}
        draw_small +: {color: #xc5d1d4 text_style: theme.font_regular{font_size: 8.5}}
        draw_number +: {color: #xc5d1d4 text_style: theme.font_code{font_size: 8}}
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
    Status,
    Sensors,
    /// Sliders alone, which are no part of this widget.
    Pose,
}

impl Page {
    pub const ALL: [Self; 3] = [Self::Status, Self::Sensors, Self::Pose];

    fn height(self, room: f64, source: DuckSource) -> f64 {
        match self {
            Self::Status => StatusRows::fit(room, source).height,
            Self::Sensors => HEAT_TOP + CELL * 8. + 28. + 3. * PLOT + 5. * ROW,
            Self::Pose => 0.,
        }
    }
}

/// How high the parts of the status page are: as the page's height allows, down to what can be read.
#[derive(Clone, Copy, Debug, PartialEq)]
struct StatusRows {
    /// One of the two rows of policy slots, a row of facts, one of moods, the table's header, a joint.
    slot: f64,
    fact: f64,
    /// Where what it senses begins.
    surfaces: f64,
    mood: f64,
    header: f64,
    joint: f64,
    gap: f64,
    /// Where the table's first joint is, and where all ends.
    joints: f64,
    height: f64,
}

impl StatusRows {
    fn fit(room: f64, source: DuckSource) -> Self {
        // A robot does not tell its moods.
        let moods = if source == DuckSource::Sim { (Emotion::ALL.len() / MOODS) as f64 } else { 0. };
        // Two lines each, however low the rest.
        let slot = 28.;
        let of = |scale: f64| {
            let [fact, mood, header, joint, gap] = [16., 14., 18., 19., 6.].map(|high| high * scale);
            let surfaces = 2. * slot + gap;
            let joints = surfaces + SURFACES + gap + (FACTS / 2) as f64 * fact + gap + if moods > 0. { moods * mood + gap } else { 0. } + header;
            Self { slot, fact, surfaces, mood, header, joint, gap, joints, height: joints + SERVOS as f64 * joint + 2. * GROUP_GAP }
        };
        let fixed = 2. * (GROUP_GAP + slot) + SURFACES;
        of(((room - fixed) / (of(1.).height - fixed)).clamp(0.74, 1.2))
    }

    /// Where joint `i`'s row begins. The legs and the head are groups of five.
    fn joint_at(&self, i: usize) -> f64 {
        self.joints + self.joint * i as f64 + GROUP_GAP * (i / 5) as f64
    }

    /// The button that pulls servo `i`'s cable, in the page.
    fn cable(&self, width: f64, i: usize) -> Rect {
        Rect { pos: dvec2(width - CABLE, self.joint_at(i) + 1.), size: dvec2(CABLE, self.joint - 2.) }
    }
}

#[derive(Clone, Debug, Default)]
pub enum GaugesAction {
    #[default]
    None,
    /// The cable of the servo with this id was clicked.
    ToggleServo(u8),
}

const ROW: f64 = 22.;
/// Between the legs' and the head's joints.
const GROUP_GAP: f64 = 3.;
const CABLE: f64 = 30.;
/// The angle at a gauge's ends, rad.
const GAUGE_RAD: f64 = 2.5;
/// A joint further than this from its goal is marked, rad.
const FAR_RAD: f32 = 10. * std::f32::consts::PI / 180.;
const HORIZON: f64 = 96.;
const HEAT_TOP: f64 = HORIZON + 3. * ROW + 14.;
const CELL: f64 = 26.;
const PLOT: f64 = 82.;
/// Moods in a row.
const MOODS: usize = 4;
/// The height of the strip with what the duck senses and shows: eight cells of the depth sensor, or
/// three lines.
const SURFACES: f64 = 40.;
/// Where the strip's parts begin: distance, feet, sound, lamp and touch, which goes to the right edge.
const SURFACE_AT: [f64; 5] = [0., 100., 200., 316., 372.];
/// Between a fact's name and its value.
const VALUE: f64 = 58.;

const fn ink(r: f32, g: f32, b: f32) -> Vec4f {
    Vec4f { x: r, y: g, z: b, w: 1. }
}
const TEXT: Vec4f = ink(0.77, 0.82, 0.83);
const QUIET: Vec4f = ink(0.58, 0.66, 0.68);
const BAD: Vec4f = ink(1., 0.50, 0.44);
const WARN: Vec4f = ink(0.99, 0.76, 0.36);
const CHOSEN: Vec4f = ink(0.10, 0.36, 0.34);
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
        _ if !servo.online => "No reply",
        0 => "",
        e if e & hardware_error::OVERHEATING != 0 => "Too hot",
        e if e & hardware_error::OVERLOAD != 0 => "Overload",
        e if e & hardware_error::INPUT_VOLTAGE != 0 => "Voltage",
        e if e & hardware_error::ELECTRICAL_SHOCK != 0 => "Electric",
        _ => "Fault",
    }
}

fn guard(badge: FallRecoveryBadge, out: &mut String) {
    let _ = match badge {
        FallRecoveryBadge::Armed => out.write_str("armed"),
        FallRecoveryBadge::Disarmed => out.write_str("off until it stands"),
        FallRecoveryBadge::Falling => out.write_str("falling, joints soft"),
        FallRecoveryBadge::Stopped => out.write_str("stopped"),
        FallRecoveryBadge::Limp => out.write_str("limp"),
        FallRecoveryBadge::PoseRamp => out.write_str("to the resting pose"),
        FallRecoveryBadge::StandUpRetry(n) => write!(out, "getting up, try {n}"),
        FallRecoveryBadge::Parked => out.write_str("parked, needs a hand"),
    };
}

/// The facts on the status page, two a row.
const FACTS: usize = 16;

/// Writes fact `i` and returns its name. What was not measured is `--`.
fn fact(i: usize, s: &DuckSnapshot, out: &mut String) -> &'static str {
    let t = &s.telemetry;
    let sim = s.source == DuckSource::Sim;
    let speeds = |[x, y, turn]: [f32; 3], out: &mut String| write!(out, "x {:+.2}  y {:+.2}  turn {:+.2}", x + 0., y + 0., turn + 0.);
    let attitude = |quat: [f32; 4], out: &mut String| {
        let [roll, pitch] = lean(quat).map(|rad| tidy(rad.to_degrees(), 10.));
        write!(out, "roll {roll:+.1}°  pitch {pitch:+.1}°")
    };
    let nothing = |out: &mut String| out.write_str("--");
    let (name, _) = match i {
        0 => ("Legs", match s.skill {
            Some(skill) => write!(out, "{}, {}", s.mode.name(), crate::skill_name(skill)),
            None => out.write_str(s.mode.name()),
        }),
        1 => ("Fall guard", {
            guard(s.recovery, out);
            Ok(())
        }),
        2 => ("Stopped", out.write_str(stop_words(s))),
        3 => ("Gain", write!(out, "{}", t.safety_gain)),
        4 => ("Asked", speeds(t.move_requested, out)),
        5 => ("Applied", speeds(t.move_applied, out)),
        6 => ("Limit", out.write_str(t.limited_by.as_str())),
        7 if sim => ("Loop", write!(out, "{:.0} Hz, {:.1} ms late, {} lost", s.loop_hz, s.jitter_us * 1e-3, s.missed_ticks)),
        // A robot tells no single step's delay.
        7 => ("Loop", write!(out, "{:.1} Hz, {} lost", s.loop_hz, s.missed_ticks)),
        8 if s.battery_v > 0. => ("Battery", write!(out, "{:.2} V  ({:.0} %)", s.battery_v, t.battery_pct)),
        8 => ("Battery", nothing(out)),
        9 if s.cpu_temp_c > 0. => ("CPU", {
            let _ = write!(out, "{:.0} °C", s.cpu_temp_c);
            if t.cpu_khz > 0 { write!(out, "  ·  {:.2} GHz", t.cpu_khz as f32 * 1e-6) } else { Ok(()) }
        }),
        9 => ("CPU", nothing(out)),
        10 if t.motor_max_c > 0. => ("Motors", write!(out, "{:.0} °C {}, mean {:.0}", t.motor_max_c, t.hottest_motor.as_str(), t.motor_mean_c)),
        10 => ("Motors", nothing(out)),
        11 if sim => ("Servo bus", write!(out, "{} / {}, {} lost", s.bus_stats.tx_packets, s.bus_stats.rx_packets, s.bus_stats.dropped)),
        11 => ("Servo bus", write!(out, "{} errors in a row", t.bus_consec_err)),
        12 if s.body_imu.orientation_us.is_some() => ("Body", attitude(s.body_imu.quat_wxyz, out)),
        12 => ("Body", nothing(out)),
        // By the body's sensor and the neck's joints, as the robot itself has it.
        13 if s.body_imu.orientation_us.is_some() => ("Head", attitude(s.link_poses[HEAD_LINK].quat.map(|v| v as f32), out)),
        13 => ("Head", nothing(out)),
        14 if sim => ("Camera", out.write_str("drawn with the view")),
        14 if t.camera_fps > 0. => ("Camera", write!(out, "{:.1} fps", t.camera_fps)),
        14 => ("Camera", nothing(out)),
        _ => ("IMU", write!(out, "{} stale reads", t.imu_stale)),
    };
    name
}

/// Rounded to a share of one, so that nothing reads as -0.0.
fn tidy(value: f32, per_one: f32) -> f32 {
    (value * per_one).round() / per_one + 0.
}

fn nearest(s: &DuckSnapshot) -> Option<u16> {
    s.tof_dist_mm.iter().zip(s.tof_status).filter(|(_, status)| tof_is_usable(*status)).map(|(mm, _)| *mm).min()
}

/// The colour of a zone of the depth sensor: one hue from the track's dark to bright, over the first
/// 1.5 m.
fn zone_ink(zone: usize, s: &DuckSnapshot) -> Vec4f {
    let near = if tof_is_usable(s.tof_status[zone]) { 0.12 + 0.88 * (1. - f32::from(s.tof_dist_mm[zone]) / 1500.).clamp(0., 1.) } else { 0. };
    TRACK + (ink(0.55, 0.96, 0.90) - TRACK) * near
}

/// A foot's load in N and whether it stands on the ground. `None` for a robot, which tells neither.
fn foot(i: usize, s: &DuckSnapshot) -> Option<(f64, bool)> {
    (s.source == DuckSource::Sim).then(|| (s.foot_loads[i], s.foot_contacts[i * 4..][..4].iter().any(|corner| corner.force[2] > 0.05)))
}

/// Writes how loud a sound is, and returns how much of its bar that fills: from -60 to 0 dB.
fn loudness(rms: Option<f32>, out: &mut String) -> f64 {
    let level = rms.map(|rms| 20. * rms.max(1e-9).log10());
    let _ = match level {
        None => out.write_str("off"),
        Some(db) if db < -60. => out.write_str("silent"),
        Some(db) => write!(out, "{:.0} dB", tidy(db, 1.)),
    };
    level.map_or(0., |db| f64::from((db / 60. + 1.).clamp(0., 1.)))
}

/// Writes the lamp's colour: its name in the switch, or its red, green and blue.
fn lamp_words(rgb: [u8; 3], out: &mut String) {
    let [r, g, b] = rgb;
    let _ = match crate::lamp_name(rgb) {
        Some(name) => out.write_str(name),
        None => write!(out, "#{r:02x}{g:02x}{b:02x}"),
    };
}

/// Writes what touches the duck: a hand, a finger, a tag. Returns whether it does, and `None` where
/// nothing could tell.
fn touch(i: usize, s: &DuckSnapshot, out: &mut String) -> Option<bool> {
    let _ = match (i, s.nfc_tag_id) {
        (0, _) => out.write_str("In hand"),
        // The robot has no pad for this, and the simulator none either.
        (1, _) => out.write_str("Touch  --"),
        (_, 0) => out.write_str("NFC tag"),
        (_, id) => match PADS.iter().find(|pad| pad.id == id) {
            Some(pad) => write!(out, "NFC {}", pad.name),
            None => write!(out, "NFC tag {id}"),
        },
    };
    match i {
        0 => Some(s.picked_up),
        1 => None,
        _ => Some(s.nfc_tag_id != 0),
    }
}

/// How wide the small letters are, in px, so that a text can be cut without laying it out.
struct Widths {
    /// The letters' size that these are for.
    size: f32,
    /// The printable ASCII characters, then the ellipsis.
    of: [f32; Self::COUNT],
}

impl Default for Widths {
    fn default() -> Self {
        Self { size: 0., of: [0.; Self::COUNT] }
    }
}

impl Widths {
    const ASCII: usize = 95;
    const COUNT: usize = Self::ASCII + 1;

    fn measure(&mut self, cx: &mut Cx2d, draw: &DrawText) {
        if self.size == draw.text_style.font_size {
            return;
        }
        self.size = draw.text_style.font_size;
        // Between two others, as a space at the end may count for nothing.
        let mut wide = |text: &str| draw.layout(cx, 0., 0., None, false, Align::default(), text).size_in_lpxs.width;
        let around = wide("00");
        let mut text = String::new();
        for (i, width) in self.of.iter_mut().enumerate() {
            text.clear();
            let c = if i < Self::ASCII { char::from(b' ' + i as u8) } else { '…' };
            text.extend(['0', c, '0']);
            *width = wide(&text) - around;
        }
    }

    fn char(&self, c: char) -> f32 {
        match c {
            ' '..='~' => self.of[c as usize - usize::from(b' ')],
            '…' => self.of[Self::ASCII],
            // The few others are signs, none wider than this.
            _ => self.of[usize::from(b'M' - b' ')],
        }
    }

    fn fits(&self, words: &str, wide: f64) -> bool {
        f64::from(words.chars().map(|c| self.char(c)).sum::<f32>()) <= wide
    }

    /// Cuts `words` to so many px, with an ellipsis where something is missing.
    fn cut(&self, words: &mut String, wide: f64) {
        if self.fits(words, wide) {
            return;
        }
        let room = wide as f32 - self.char('…');
        let (mut x, mut end) = (0., 0);
        for (i, c) in words.char_indices() {
            x += self.char(c);
            if x > room {
                break;
            }
            end = i + c.len_utf8();
        }
        words.truncate(end);
        words.push('…');
    }
}

/// The numbers in a joint's row, each with its column's width in characters.
const NUMBERS: [(&str, usize); 6] = [("Pos°", 7), ("Goal°", 7), ("Err°", 7), ("rad/s", 6), ("", 6), ("°C", 4)];

/// Writes number `column` of joint `i`. What was not measured is `--`.
fn joint_number(column: usize, i: usize, s: &DuckSnapshot, out: &mut String) {
    let servo = &s.servo_health[i];
    let _ = match column {
        0 => write!(out, "{:.1}", tidy(servo.angle_rad.to_degrees(), 10.)),
        1 => write!(out, "{:.1}", tidy(servo.goal_rad.to_degrees(), 10.)),
        2 => write!(out, "{:+.1}", tidy((servo.angle_rad - servo.goal_rad).to_degrees(), 10.)),
        3 if servo.vel_rad_s.abs() >= 9.95 => write!(out, "{:.1}", servo.vel_rad_s),
        3 => write!(out, "{:.2}", tidy(servo.vel_rad_s, 100.)),
        4 if s.source == DuckSource::Sim => write!(out, "{:.2}", tidy(servo.torque_nm, 100.)),
        4 => write!(out, "{:.0}", tidy(s.current_ma[i], 1.)),
        _ if servo.temp_c > 0. => write!(out, "{:.0}", servo.temp_c),
        _ => out.write_str("--"),
    };
}

/// What is wrong with joint `i`, and the colour of its bar.
fn joint_state(i: usize, s: &DuckSnapshot, out: &mut String) -> Vec4f {
    let servo = &s.servo_health[i];
    let problem = fault(servo);
    match s.telemetry.impact_guard[i] {
        _ if !problem.is_empty() => out.push_str(problem),
        0 => {
            out.push_str("ok");
            return if (servo.angle_rad - servo.goal_rad).abs() > FAR_RAD { WARN } else { MARK };
        }
        guard => _ = write!(out, "Guard {guard}"),
    }
    BAD
}

#[derive(Script, ScriptHook, Widget)]
pub struct DuckGauges {
    #[uid] uid: WidgetUid,
    #[walk] walk: Walk,
    #[redraw] #[rust] area: Area,
    #[live] draw_ground: DrawColor,
    #[live] draw_rect: DrawColor,
    #[live] draw_pill: DrawColor,
    #[live] draw_horizon: DuckHorizon,
    #[live] draw_text: DrawText,
    #[live] draw_head: DrawText,
    /// The status page's: names, and numbers whose digits are all as wide.
    #[live] draw_small: DrawText,
    #[live] draw_number: DrawText,
    #[rust(DuckSnapshot::new(DuckSource::Sim))] snapshot: DuckSnapshot,
    #[rust] page: Page,
    /// The height that the status page may fill.
    #[rust] room: f64,
    /// Where the pointer is, for the distance under it.
    #[rust] pointer: Option<Vec2d>,
    #[rust] words: String,
    #[rust] widths: Widths,
}

impl DuckGauges {
    pub fn show(&mut self, cx: &mut Cx, page: Page, room: f64, snapshot: &DuckSnapshot) {
        // What is heard changes also while the duck stands still.
        let sounds = (snapshot.mic_rms, snapshot.spk_rms) != (self.snapshot.mic_rms, self.snapshot.spk_rms);
        if page != self.page || room != self.room || sounds || snapshot.step != self.snapshot.step || snapshot.source != self.snapshot.source {
            (self.page, self.room, self.snapshot) = (page, room, *snapshot);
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
        self.text(cx, at + dvec2(132., 0.), TEXT, value);
        at + dvec2(0., ROW)
    }

    /// The width of a character and the height of a line.
    fn measure(cx: &mut Cx2d, draw: &DrawText) -> (f64, f64) {
        let size = draw.layout(cx, 0., 0., None, false, Align::default(), "0").size_in_lpxs;
        (f64::from(size.width), f64::from(size.height))
    }

    fn pill(&mut self, cx: &mut Cx2d, pos: Vec2d, size: Vec2d, color: Vec4f) {
        self.draw_pill.color = color;
        self.draw_pill.draw_abs(cx, Rect { pos, size });
    }

    /// A bar that is filled to `part`.
    fn bar(&mut self, cx: &mut Cx2d, pos: Vec2d, size: Vec2d, part: f64) {
        self.rect(cx, pos, size, TRACK);
        self.rect(cx, pos, dvec2(size.x * part.clamp(0., 1.), size.y), MARK);
    }

    /// Draws `words` in small letters, cut to `wide`.
    fn small_in(&mut self, cx: &mut Cx2d, pos: Vec2d, color: Vec4f, wide: f64) {
        self.widths.cut(&mut self.words, wide);
        self.small(cx, pos, color);
    }

    /// Draws `words` in small letters.
    fn small(&mut self, cx: &mut Cx2d, pos: Vec2d, color: Vec4f) {
        self.draw_small.color = color;
        self.draw_small.draw_abs(cx, pos, &self.words);
    }

    fn small_text(&mut self, cx: &mut Cx2d, pos: Vec2d, color: Vec4f, words: &str) {
        self.draw_small.color = color;
        self.draw_small.draw_abs(cx, pos, words);
    }

    fn draw_status(&mut self, cx: &mut Cx2d, rect: Rect) {
        let s = self.snapshot;
        if s.source == DuckSource::LiveLink && !s.connected {
            // What it last said is no longer known to be so.
            self.text(cx, rect.pos, QUIET, format_args!("No robot is connected."));
            return;
        }
        let rows = StatusRows::fit(self.room, s.source);
        let (_, line) = Self::measure(cx, &self.draw_small);
        self.widths.measure(cx, &self.draw_small);
        let mut at = rect.pos;
        // First, as all letters are drawn with the first ones, and its pills go under them.
        self.draw_surfaces(cx, Rect { pos: at + dvec2(0., rows.surfaces), size: dvec2(rect.size.x, SURFACES) }, line);
        self.draw_slots(cx, Rect { pos: at, size: dvec2(rect.size.x, rows.slot * 2.) }, line);
        at.y += rows.surfaces + SURFACES + rows.gap;
        let half = rect.size.x * 0.5;
        for i in 0..FACTS {
            let pos = at + dvec2((i % 2) as f64 * half, (i / 2) as f64 * rows.fact + (rows.fact - line) * 0.5);
            self.words.clear();
            let name = fact(i, &s, &mut self.words);
            let color = match i {
                2 if self.words != "no" => BAD,
                6 if !matches!(self.words.as_str(), "none" | "deadman") => WARN,
                _ => TEXT,
            };
            self.small_in(cx, pos + dvec2(VALUE, 0.), color, half - VALUE - 6.);
            self.small_text(cx, pos, QUIET, name);
        }
        at.y += (FACTS / 2) as f64 * rows.fact + rows.gap;
        if s.source == DuckSource::Sim {
            let cell = rect.size.x / MOODS as f64;
            for (i, emotion) in Emotion::ALL.into_iter().enumerate() {
                let pos = at + dvec2((i % MOODS) as f64 * cell, (i / MOODS) as f64 * rows.mood);
                let weight = f64::from(s.emotion_weights[emotion as usize].clamp(0., 1.));
                self.bar(cx, pos + dvec2(50., rows.mood * 0.5 - 2.5), dvec2(cell - 50. - 46., 5.), weight);
                let words = pos + dvec2(0., (rows.mood - line) * 0.5);
                self.small_text(cx, words, QUIET, emotion.name());
                self.words.clear();
                let _ = write!(self.words, "{:.0} %", weight * 100.);
                self.small(cx, words + dvec2(cell - 41., 0.), TEXT);
            }
        }
        self.draw_joints(cx, rect, rows, line);
    }

    /// What the duck senses and shows, in one strip: the depth sensor, the feet, the sound, the beak, the
    /// lamp, and what touches it.
    fn draw_surfaces(&mut self, cx: &mut Cx2d, rect: Rect, line: f64) {
        const CELL: f64 = SURFACES / 8.;
        const BAR: f64 = 5.;
        let s = self.snapshot;
        let step = SURFACES / 3.;
        // A line's words, and something `high` in its middle.
        let at = |part: usize, row: usize, x: f64, high: f64| rect.pos + dvec2(SURFACE_AT[part] + x, (row as f64 + 0.5) * step - high * 0.5);

        for zone in 0..TOF_ZONES {
            let pos = rect.pos + dvec2((zone % 8) as f64, (zone / 8) as f64) * CELL;
            self.rect(cx, pos, dvec2(CELL - 1., CELL - 1.), zone_ink(zone, &s));
        }
        self.small_text(cx, at(0, 0, SURFACES + 6., line), QUIET, "Nearest");
        self.words.clear();
        let _ = match nearest(&s) {
            Some(mm) => write!(self.words, "{mm} mm"),
            None => self.words.write_str("--"),
        };
        self.small_in(cx, at(0, 1, SURFACES + 6., line), TEXT, 48.);

        self.small_text(cx, at(1, 0, 0., line), QUIET, "Feet");
        for (i, name) in ["L", "R"].into_iter().enumerate() {
            let told = foot(i, &s);
            // Bright while it stands on the ground.
            let stands = told.is_some_and(|(_, stands)| stands);
            self.pill(cx, at(1, i + 1, 0., 7.), dvec2(7., 7.), if stands { MARK } else { TRACK });
            self.small_text(cx, at(1, i + 1, 11., line), if stands { TEXT } else { QUIET }, name);
            // The bar ends at 15 N: a step lands harder than the duck weighs.
            self.bar(cx, at(1, i + 1, 20., BAR), dvec2(34., BAR), told.map_or(0., |(load, _)| load / 15.));
            self.words.clear();
            let _ = match told {
                Some((load, _)) => write!(self.words, "{:.1} N", load.max(0.)),
                None => self.words.write_str("--"),
            };
            self.small_in(cx, at(1, i + 1, 58., line), TEXT, 40.);
        }

        for (row, name) in ["Mic", "Voice", "Beak"].into_iter().enumerate() {
            self.small_text(cx, at(2, row, 0., line), QUIET, name);
            self.words.clear();
            let part = match row {
                0 => loudness(s.mic_rms, &mut self.words),
                1 => loudness(Some(s.spk_rms), &mut self.words),
                _ => {
                    let _ = write!(self.words, "{:.0} %", tidy(s.beak_open * 100., 1.));
                    s.beak_open.into()
                }
            };
            self.bar(cx, at(2, row, 32., BAR), dvec2(36., BAR), part);
            self.small_in(cx, at(2, row, 72., line), TEXT, 40.);
        }

        self.small_text(cx, at(3, 0, 0., line), QUIET, "Lamp");
        let [r, g, b] = s.flashlight_rgb.map(|v| f32::from(v) / 255.);
        self.pill(cx, at(3, 1, 0., 10.), dvec2(34., 10.), if s.flashlight_rgb == [0; 3] { TRACK } else { ink(r, g, b) });
        self.words.clear();
        lamp_words(s.flashlight_rgb, &mut self.words);
        self.small_in(cx, at(3, 2, 0., line), TEXT, 52.);

        let wide = rect.size.x - SURFACE_AT[4];
        for i in 0..3 {
            self.words.clear();
            let is_on = touch(i, &s, &mut self.words) == Some(true);
            self.pill(cx, at(4, i, 0., step - 1.), dvec2(wide, step - 1.), if is_on { MARK } else { TRACK });
            self.small_in(cx, at(4, i, 8., line), if is_on { ink(0.04, 0.10, 0.11) } else { QUIET }, wide - 14.);
        }
    }

    /// The seven places for policies, four and three, the one that drives marked.
    fn draw_slots(&mut self, cx: &mut Cx2d, rect: Rect, line: f64) {
        let size = dvec2(rect.size.x / 4., rect.size.y / 2.);
        for (i, (slot, info)) in POLICY_SLOTS.into_iter().zip(self.snapshot.telemetry.policy_slots).enumerate() {
            let pos = rect.pos + dvec2((i % 4) as f64 * size.x, (i / 4) as f64 * size.y);
            self.rect(cx, pos, size - dvec2(3., 3.), if info.active { CHOSEN } else { TRACK });
            // The two lines share what the cell has, and may touch.
            let step = ((size.y - 3.) * 0.5).min(line);
            let top = (size.y - 3. - step - line) * 0.5;
            self.small_text(cx, pos + dvec2(5., top), if info.active { MARK } else { QUIET }, slot);
            let (model, wide) = (info.model.as_str(), size.x - 3. - 8.);
            self.words.clear();
            // Without its ending where that helps.
            self.words.push_str(match model {
                "" => "(none)",
                _ if self.widths.fits(model, wide) => model,
                _ => model.strip_suffix(".onnx").unwrap_or(model),
            });
            self.small_in(cx, pos + dvec2(5., top + step), if info.active { GOAL } else if model.is_empty() { QUIET } else { TEXT }, wide);
        }
    }

    /// Every joint in a row of its own.
    fn draw_joints(&mut self, cx: &mut Cx2d, rect: Rect, rows: StatusRows, line: f64) {
        const NAME: f64 = 84.;
        const STATE: f64 = 46.;
        const SPACE: f64 = 4.;
        let s = self.snapshot;
        let sim = s.source == DuckSource::Sim;
        let (digit, number_line) = Self::measure(cx, &self.draw_number);
        let numbers = NUMBERS.iter().map(|(_, wide)| *wide as f64 * digit).sum::<f64>();
        let state_at = rect.size.x - STATE - if sim { CABLE + SPACE } else { 0. };
        let bar_wide = (state_at - 2. * SPACE - numbers - NAME).max(20.);
        let first = NAME + bar_wide;

        let head = rect.pos + dvec2(0., rows.joints - rows.header + (rows.header - line) * 0.5);
        self.small_text(cx, head, QUIET, "#   Joint");
        self.small_text(cx, head + dvec2(NAME, 0.), QUIET, "Angle | goal");
        let mut right = first;
        for (column, (name, wide)) in NUMBERS.into_iter().enumerate() {
            right += wide as f64 * digit;
            let name = if column == 4 { if sim { "Nm" } else { "mA" } } else { name };
            let wide = self.draw_small.layout(cx, 0., 0., None, false, Align::default(), name).size_in_lpxs.width;
            self.small_text(cx, head + dvec2(right - f64::from(wide), 0.), QUIET, name);
        }
        self.small_text(cx, head + dvec2(state_at, 0.), QUIET, "State");

        for (i, name) in JOINT_NAMES.into_iter().enumerate() {
            let servo = s.servo_health[i];
            let at = rect.pos + dvec2(0., rows.joint_at(i));
            let words = at + dvec2(0., (rows.joint - line) * 0.5);
            if i % 2 == 0 {
                self.rect(cx, at, dvec2(rect.size.x, rows.joint), ink(0.143, 0.182, 0.204));
            }
            self.words.clear();
            let _ = write!(self.words, "{}", i + 1);
            self.small(cx, words, QUIET);
            self.small_text(cx, words + dvec2(18., 0.), TEXT, name);

            self.words.clear();
            let color = joint_state(i, &s, &mut self.words);
            self.small_in(cx, words + dvec2(state_at, 0.), if color == BAD { BAD } else { QUIET }, STATE);

            let high = 7.;
            let bar = at + dvec2(NAME, (rows.joint - high) * 0.5);
            let place = |rad: f32| (0.5 + f64::from(rad) / GAUGE_RAD * 0.5).clamp(0., 1.) * bar_wide;
            let (zero, angle) = (place(0.), place(servo.angle_rad));
            self.rect(cx, bar, dvec2(bar_wide, high), TRACK);
            self.rect(cx, bar + dvec2(zero.min(angle), 0.), dvec2((angle - zero).abs().max(1.), high), color);
            self.rect(cx, bar + dvec2((place(servo.goal_rad) - 1.).max(0.), -2.), dvec2(2., high + 4.), GOAL);

            let mut right = first;
            for (column, (_, wide)) in NUMBERS.into_iter().enumerate() {
                right += wide as f64 * digit;
                self.words.clear();
                joint_number(column, i, &s, &mut self.words);
                self.draw_number.color = if column == 2 && color != MARK { color } else if column == 0 { TEXT } else { QUIET };
                // ASCII, so a byte is a character.
                let pos = at + dvec2(right - self.words.len() as f64 * digit, (rows.joint - number_line) * 0.5);
                self.draw_number.draw_abs(cx, pos, &self.words);
            }
            if sim {
                let cable = rows.cable(rect.size.x, i);
                let pos = rect.pos + cable.pos;
                self.rect(cx, pos, cable.size, if servo.online { ink(0.21, 0.27, 0.30) } else { ink(0.45, 0.20, 0.18) });
                let word = if servo.online { "On" } else { "Off" };
                let wide = self.draw_small.layout(cx, 0., 0., None, false, Align::default(), word).size_in_lpxs.width;
                self.small_text(cx, pos + (cable.size - dvec2(f64::from(wide), line)) * 0.5, TEXT, word);
            }
        }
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
            self.rect(cx, cell.pos, cell.size, zone_ink(zone, &self.snapshot));
            if self.pointer.is_some_and(|p| cell.contains(p)) {
                under = Some((zone, usable, mm));
            }
        }
        let nearest = nearest(&self.snapshot);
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
        at.y += PLOT;
        let bus = self.snapshot.bus_stats;
        self.draw_head.draw_abs(cx, at, "Servo bus");
        at.y += ROW;
        at = self.fact(cx, at, "Asked  /  answers", format_args!("{}  /  {}", bus.tx_packets, bus.rx_packets));
        at = self.fact(cx, at, "Asked again  /  lost", format_args!("{}  /  {}", bus.retries, bus.dropped));
        at = self.fact(cx, at, "Broken  /  too late", format_args!("{}  /  {}", bus.crc_errors, bus.timeouts));
        self.fact(cx, at, "Bus busy", format_args!("{:.0} %", bus.bus_load_pct));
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
        let rect = cx.walk_turtle(Walk { height: Size::Fixed(self.page.height(self.room, self.snapshot.source)), ..walk });
        self.draw_ground.draw_abs(cx, rect);
        self.area = self.draw_ground.area();
        match self.page {
            Page::Status => self.draw_status(cx, rect),
            Page::Sensors => self.draw_sensors(cx, rect),
            Page::Pose => {}
        }
        DrawStep::done()
    }

    fn handle_event(&mut self, cx: &mut Cx, event: &Event, _scope: &mut Scope) {
        let hit = event.hits(cx, self.area);
        let rect = self.area.rect(cx);
        let sim = self.snapshot.source == DuckSource::Sim;
        let rows = StatusRows::fit(self.room, self.snapshot.source);
        let cable = |at: Vec2d| (0..SERVOS).find(|&i| self.page == Page::Status && sim && rows.cable(rect.size.x, i).contains(at - rect.pos));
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
    use crate::test_alloc::measured;

    #[test]
    fn the_status_fills_its_page_and_shows_every_joint() {
        for source in [DuckSource::Sim, DuckSource::LiveLink] {
            // What the page has in a window of 1400x880 and of 1100x720.
            for room in [625., 465.] {
                let rows = StatusRows::fit(room, source);
                assert!(rows.height <= room && rows.joint >= 14., "{room}: {rows:?}");
                assert!((rows.joint_at(SERVOS - 1) + rows.joint - rows.height).abs() < 1e-6);
                for i in 1..SERVOS {
                    let [above, below] = [i - 1, i].map(|i| rows.cable(462., i));
                    assert!(above.pos.y + above.size.y <= below.pos.y && below.pos.x + below.size.x <= 462.);
                }
            }
            // Before its first layout, and in a tiny window, it is as low as can be read, and scrolls.
            assert_eq!(StatusRows::fit(0., source), StatusRows::fit(100., source));
        }
    }

    #[test]
    fn the_status_is_written_without_allocating() {
        let mut out = String::with_capacity(64);
        for source in [DuckSource::Sim, DuckSource::LiveLink] {
            let mut s = DuckSnapshot::new(source);
            (s.battery_v, s.cpu_temp_c, s.body_imu.orientation_us) = (7.21, 59.4, Some(1));
            (s.telemetry.motor_max_c, s.telemetry.cpu_khz, s.telemetry.battery_pct) = (36., 1_800_000, 38.2);
            s.telemetry.hottest_motor.set("mouth");
            (s.recovery, s.telemetry.impact_guard[2]) = (FallRecoveryBadge::StandUpRetry(3), 2);
            let allocations = measured(|| {
                for i in 0..FACTS {
                    out.clear();
                    fact(i, &s, &mut out);
                    assert!(!out.is_empty() || i == 6);
                }
                for i in 0..3 {
                    out.clear();
                    touch(i, &s, &mut out);
                    loudness(Some(0.1), &mut out);
                    lamp_words([1, 2, 3], &mut out);
                    WIDTHS.cut(&mut out, 60.);
                }
                for i in 0..SERVOS {
                    for column in 0..NUMBERS.len() {
                        out.clear();
                        joint_number(column, i, &s, &mut out);
                    }
                    joint_state(i, &s, &mut out);
                }
            });
            assert_eq!(allocations, 0);
        }
    }

    #[test]
    fn facts_and_joints_read_as_measured() {
        let mut s = DuckSnapshot::new(DuckSource::LiveLink);
        fn told(i: usize, s: &DuckSnapshot) -> String {
            let mut out = String::new();
            let name = fact(i, s, &mut out);
            format!("{name}: {out}")
        }
        assert_eq!([8, 9, 10, 12, 13, 14].map(|i| told(i, &s)), ["Battery: --", "CPU: --", "Motors: --", "Body: --", "Head: --", "Camera: --"]);
        let t = &mut s.telemetry;
        (t.move_requested, t.move_applied) = ([0.4, 0., -1.2], [0.1, -0., -0.2]);
        (t.battery_pct, t.motor_max_c, t.motor_mean_c, t.cpu_khz, t.camera_fps, t.safety_gain) = (38.2, 36., 28.5, 1_800_000, 29.9, 200);
        t.hottest_motor.set("mouth");
        t.limited_by.set("deadman");
        (s.battery_v, s.cpu_temp_c) = (7.21, 59.4);
        assert_eq!([3, 4, 5, 6].map(|i| told(i, &s)), ["Gain: 200", "Asked: x +0.40  y +0.00  turn -1.20", "Applied: x +0.10  y +0.00  turn -0.20", "Limit: deadman"]);
        assert_eq!([8, 9, 10, 14].map(|i| told(i, &s)), ["Battery: 7.21 V  (38 %)", "CPU: 59 °C  ·  1.80 GHz", "Motors: 36 °C mouth, mean 28", "Camera: 29.9 fps"]);

        let joint = |i: usize, s: &DuckSnapshot| {
            let mut out = String::new();
            for column in 0..NUMBERS.len() {
                joint_number(column, i, s, &mut out);
                out.push(' ');
            }
            let color = joint_state(i, s, &mut out);
            (out, color)
        };
        let servo = &mut s.servo_health[3];
        (servo.online, servo.angle_rad, servo.goal_rad, servo.vel_rad_s) = (true, 0.5, 0.49, -0.001);
        s.current_ma[3] = 212.4;
        assert_eq!(joint(3, &s), ("28.6 28.1 +0.6 0.00 212 -- ok".into(), MARK));
        s.servo_health[3].goal_rad = 0.2;
        assert_eq!(joint(3, &s).1, WARN);
        s.telemetry.impact_guard[3] = 2;
        assert_eq!(joint(3, &s), ("28.6 11.5 +17.2 0.00 212 -- Guard 2".into(), BAD));
        s.servo_health[3].online = false;
        assert!(joint(3, &s).0.ends_with("No reply"));
        // The widest numbers fit their columns with a space between.
        (s.servo_health[3].angle_rad, s.servo_health[3].goal_rad, s.servo_health[3].vel_rad_s, s.current_ma[3]) = (-3.1, 3.1, -10.8, -1750.);
        for (column, (_, wide)) in NUMBERS.into_iter().enumerate() {
            let mut out = String::new();
            joint_number(column, 3, &s, &mut out);
            assert!(out.len() < wide, "{out}");
        }
    }

    /// Every character as wide as the next.
    const WIDTHS: Widths = Widths { size: 1., of: [5.; Widths::COUNT] };

    #[test]
    fn a_text_ends_where_its_column_does() {
        // The most characters that `limited_by` can hold on the narrowest page.
        for (words, wide, cut) in [("deadman, accel, top speed, tilt, held", 167., "deadman, accel, top speed, tilt,…"), ("WALK_EXPERIMENT_1", 60., "WALK_EXPERI…"), ("36 °C", 25., "36 °C"), ("36 °C", 24., "36 …"), ("x", 1., "…")] {
            let mut out = String::from(words);
            WIDTHS.cut(&mut out, wide);
            assert_eq!(out, cut);
            assert!(WIDTHS.fits(&out, wide.max(5.)));
        }
    }

    #[test]
    fn what_it_senses_and_shows_reads_as_measured() {
        fn told<T>(write: impl FnOnce(&mut String) -> T) -> (String, T) {
            let mut out = String::new();
            let value = write(&mut out);
            (out, value)
        }
        let mut s = DuckSnapshot::new(DuckSource::Sim);
        assert_eq!([0, 1, 2].map(|i| told(|out| touch(i, &s, out)).1), [Some(false), None, Some(false)]);
        (s.picked_up, s.nfc_tag_id) = (true, 2);
        assert_eq!([0, 2].map(|i| told(|out| touch(i, &s, out))), [("In hand".into(), Some(true)), ("NFC home dock".into(), Some(true))]);
        s.nfc_tag_id = 77;
        assert_eq!(told(|out| touch(2, &s, out)).0, "NFC tag 77");

        assert_eq!([None, Some(0.), Some(1.), Some(0.1)].map(|rms| told(|out| loudness(rms, out)).0), ["off", "silent", "0 dB", "-20 dB"]);
        assert!((told(|out| loudness(Some(0.1), out)).1 - 2. / 3.).abs() < 1e-6);
        assert_eq!([[0; 3], [255, 150, 20], [1, 2, 255]].map(|rgb| told(|out| lamp_words(rgb, out)).0), ["Off", "Amber", "#0102ff"]);

        // One corner of the right foot is on the ground. A robot does not tell.
        (s.foot_loads, s.foot_contacts[6].force[2]) = ([0., 2.5], 2.5);
        assert_eq!([0, 1].map(|i| foot(i, &s)), [Some((0., false)), Some((2.5, true))]);
        s.source = DuckSource::LiveLink;
        assert_eq!(foot(1, &s), None);

        // Nearer is brighter, and what was not measured is dark, whatever its number.
        s.tof_dist_mm[..2].copy_from_slice(&[100, 1400]);
        s.tof_status[..2].fill(5);
        let [near, far, none] = [0, 1, 2].map(|zone| zone_ink(zone, &s).y);
        assert!(near > far && far > none && none == TRACK.y);
        assert_eq!(nearest(&s), Some(100));
    }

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
