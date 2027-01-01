//! A game controller drives the duck: one stick walks it, the other turns it and moves its head, and
//! the buttons do what the screen's buttons do.
//!
//! [`Controller::tick`] is a plain function of its state and the pad's: it takes no lock. The platform
//! counts every press (`GamepadState::presses`), so a tap between two frames is never missed. Sticks
//! that were held through a stop, a lost link or another duck count again only once they were let go.
//! While nothing is touched it wishes for nothing, and the screen, the keys and the model go on alone.
//!
//! DOD budget: one tick a frame, O(17 buttons + 7 axes), no allocation; all state is `Copy`, 320 bytes
//! at most. The names of the devices are read only when the list of devices has changed.
use crate::companion::gaze::{clamped, for_body, look};
use crate::companion::host::Idle;
use crate::get_up::Goal;
use crate::home::{Action, HomeOrder};
use crate::ai::voice::Mic;
use crate::link::SkillRequest;
use crate::types::{DuckSource, Notice, Stick, UiCmd};
use crate::{can_do, lamp_index, App, EMOTIONS, LAMP, LIVE_SPEEDS, SIM_SPEEDS};
use fab_microduck::behavior::DuckMode;
use makepad_widgets::makepad_platform::event::game_input::{gamepad_button as button, GameInputState, GamepadHapticPulse, GamepadState};
use makepad_widgets::makepad_platform::game_input::CxGameInputApi;
use makepad_widgets::*;

script_mod! {
    use mod.prelude.widgets.*
    use mod.widgets.*

    mod.draw.DuckPadGlyph = mod.std.set_type_default() do #(DuckPadGlyph::script_shader(vm)){
        ..mod.draw.DrawQuad
        pixel: fn(){
            let sdf = Sdf2d.viewport(self.pos * self.rect_size)
            let mid = self.rect_size.y * 0.5
            let ring = mix(vec4(0.24, 0.31, 0.34, 1.0), vec4(0.36, 0.58, 0.56, 1.0), self.on)
            let dot = mix(vec4(0.36, 0.43, 0.46, 1.0), vec4(0.37, 0.88, 0.78, 1.0), self.on)
            sdf.circle(9.0, mid, 7.5)
            sdf.stroke(ring, 1.2)
            sdf.circle(9.0 + self.left_x * 4.5, mid - self.left_y * 4.5, 3.0)
            sdf.fill(dot)
            sdf.circle(28.0, mid, 7.5)
            sdf.stroke(ring, 1.2)
            sdf.circle(28.0 + self.right_x * 4.5, mid - self.right_y * 4.5, 3.0)
            sdf.fill(dot)
            // Lit while any button is held.
            sdf.circle(44.0, mid, 3.5)
            sdf.fill(mix(ring, vec4(0.99, 0.76, 0.36, 1.0), self.press))
            // The speed gear: one, two or three marks.
            sdf.circle(54.0, mid + 5.0, 1.6)
            sdf.fill(dot)
            sdf.circle(54.0, mid, 1.6)
            sdf.fill(mix(ring, dot, step(0.5, self.gear)))
            sdf.circle(54.0, mid - 5.0, 1.6)
            sdf.fill(mix(ring, dot, step(1.5, self.gear)))
            return sdf.result
        }
    }

    mod.widgets.DuckPadSticks = set_type_default() do #(DuckPadSticks::register_widget(vm)){
        width: 58
        height: 18
        draw_glyph: mod.draw.DuckPadGlyph{}
    }
}

#[derive(Script, ScriptHook)]
#[repr(C)]
pub struct DuckPadGlyph {
    #[deref] draw_super: DrawQuad,
    #[live] left_x: f32,
    #[live] left_y: f32,
    #[live] right_x: f32,
    #[live] right_y: f32,
    #[live] press: f32,
    #[live] on: f32,
    #[live] gear: f32,
}

/// The sticks, a light for the buttons and the gear, as they are now.
#[derive(Script, ScriptHook, Widget)]
pub struct DuckPadSticks {
    #[uid] uid: WidgetUid,
    #[walk] walk: Walk,
    #[redraw] #[live] draw_glyph: DuckPadGlyph,
    #[rust] shown: Glance,
}

impl DuckPadSticks {
    fn show(&mut self, cx: &mut Cx, glance: Glance) {
        if glance != self.shown {
            self.shown = glance;
            self.draw_glyph.redraw(cx);
        }
    }
}

impl Widget for DuckPadSticks {
    fn draw_walk(&mut self, cx: &mut Cx2d, _scope: &mut Scope, walk: Walk) -> DrawStep {
        let Glance { sticks, press, on, gear } = self.shown;
        let part = |i: usize| f32::from(sticks[i]) / GLANCE_STEPS;
        let glyph = &mut self.draw_glyph;
        (glyph.left_x, glyph.left_y, glyph.right_x, glyph.right_y) = (part(0), part(1), part(2), part(3));
        (glyph.press, glyph.on, glyph.gear) = (f32::from(u8::from(press)), f32::from(u8::from(on)), f32::from(gear));
        glyph.draw_walk(cx, walk);
        DrawStep::done()
    }

    fn handle_event(&mut self, _cx: &mut Cx, _event: &Event, _scope: &mut Scope) {}
}

/// What the screen shows of the pad. Coarse, so that a stick at rest that trembles redraws nothing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Glance {
    sticks: [i8; 4],
    press: bool,
    on: bool,
    gear: u8,
}
const GLANCE_STEPS: f32 = 16.;

/// A stick this close to its middle is at rest, and a trigger this little pulled.
const DEAD: f32 = 0.12;
const TRIGGER_DEAD: f32 = 0.06;
/// How fast an axis follows its stick, and how fast it goes back to rest, full travels a second.
const RISES: f32 = 4.;
const FALLS: f32 = 8.;
/// A pad that has just come counts only after this, s: the button that woke it is still held then.
const SETTLES: f64 = 0.5;
/// When it is greeted, s: its motors take a moment to start.
const GREETS: f64 = 0.8;
/// How often the head and the body are told their pose while they move, s.
const POSE_EVERY: f64 = 1. / 30.;
/// How far the head goes at full travel: down, left, and to the right shoulder, rad.
const LOOK: [f32; 3] = [0.8, 0.87, 0.4];
/// The body's height at full travel down and up, m.
const HEIGHT: [f32; 2] = [0.03, 0.008];
/// An emote shakes the head for so long, s, this far, rad, and so many times a second.
const WIGGLE_S: f64 = 0.9;
const WIGGLE: f32 = 0.22;
const WIGGLE_HZ: f32 = 2.8;

/// The gears' shares of the full speeds. The walking policy, the same in the simulator and on the robot, stands
/// still when asked for much less than the full turn or side-step, so only the walk ahead has gears.
const SIM_GEARS: [[f32; 3]; 3] = [[0.7, 1., 1.], [0.85, 1., 1.], [1.; 3]];
const LIVE_GEARS: [[f32; 3]; 3] = [[0.7, 1., 1.], [0.85, 1., 1.], [1.; 3]];
pub const GEAR_NAMES: [&str; 3] = ["slow", "normal", "fast"];

/// Forward, left (m/s) and turning left (rad/s) at full travel: never more than the keys ask for.
fn top_speeds(source: DuckSource, gear: u8) -> [f32; 3] {
    let (most, gears) = match source {
        DuckSource::Sim => (SIM_SPEEDS, SIM_GEARS),
        DuckSource::LiveLink => (LIVE_SPEEDS, LIVE_GEARS),
    };
    std::array::from_fn(|i| most[i] * gears[usize::from(gear).min(2)][i])
}

/// Fine near the middle, full at the end.
fn expo(t: f32) -> f32 {
    0.35 * t + 0.65 * t * t * t
}

/// A stick without its dead zone, which is round, so that a slow diagonal stays one.
fn stick(v: Vec2f) -> [f32; 2] {
    let far = v.x.hypot(v.y);
    if !far.is_finite() || far < DEAD {
        return [0.; 2];
    }
    let scale = expo((far.min(1.) - DEAD) / (1. - DEAD)) / far;
    [v.x * scale, v.y * scale]
}

fn trigger(v: f32) -> f32 {
    if v > TRIGGER_DEAD { expo((v.min(1.) - TRIGGER_DEAD) / (1. - TRIGGER_DEAD)) } else { 0. }
}

/// Goes from `at` towards `to` for `seconds`; to rest and through it faster than away from it.
fn follow(at: f32, to: f32, seconds: f32) -> f32 {
    let rate = if to.abs() < at.abs() || to * at < 0. { FALLS } else { RISES };
    at + (to - at).clamp(-rate * seconds, rate * seconds)
}

const fn bit(button: usize) -> u32 {
    1 << button
}

/// Held together they are the emergency stop. Home alone is one too.
const STOP_CHORDS: [u32; 2] = [bit(button::SELECT) | bit(button::START), bit(button::LEFT_THUMB) | bit(button::RIGHT_THUMB)];

/// What a button asks for once.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u16)]
pub enum Press {
    EStop = 1,
    Stand = 1 << 1,
    Halt = 1 << 2,
    Emote = 1 << 3,
    EmoteBefore = 1 << 4,
    EmoteAfter = 1 << 5,
    Quack = 1 << 6,
    Gear = 1 << 7,
    Centre = 1 << 8,
    Idle = 1 << 9,
    Lamp = 1 << 10,
    Lights = 1 << 11,
    Power = 1 << 12,
}

impl Press {
    const ALL: [Self; 13] = [
        Self::EStop, Self::Stand, Self::Halt, Self::Emote, Self::EmoteBefore, Self::EmoteAfter, Self::Quack, Self::Gear, Self::Centre, Self::Idle,
        Self::Lamp, Self::Lights, Self::Power,
    ];
    /// The buttons, and what each does alone and with LB held.
    const KEYS: [(usize, Self, Self); 9] = [
        (button::A, Self::Stand, Self::Stand),
        (button::B, Self::Halt, Self::Halt),
        (button::X, Self::Emote, Self::Emote),
        (button::RIGHT_SHOULDER, Self::Quack, Self::Quack),
        (button::START, Self::Power, Self::Power),
        (button::DPAD_UP, Self::Gear, Self::Centre),
        (button::DPAD_DOWN, Self::Idle, Self::Idle),
        (button::DPAD_LEFT, Self::EmoteBefore, Self::Lights),
        (button::DPAD_RIGHT, Self::EmoteAfter, Self::Lamp),
    ];
}

/// Those of one frame.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Presses(u16);

impl Presses {
    fn has(self, press: Press) -> bool {
        self.0 & press as u16 != 0
    }

    pub fn iter(self) -> impl Iterator<Item = Press> {
        Press::ALL.into_iter().filter(move |press| self.has(*press))
    }
}

/// The duck as the pad must know it in this frame.
#[derive(Clone, Copy, Debug)]
pub struct Duck {
    /// Which one it is: the robot's session, or `None` without a link.
    pub id: (DuckSource, Option<u32>),
    /// It is there, not stopped, and has its torque.
    pub is_ready: bool,
    /// It fell, was stopped or broke.
    pub is_alarmed: bool,
    /// The scene shows it. Out of sight it obeys the emergency stop alone.
    pub is_seen: bool,
}

/// What the pad wants in one frame.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Wish {
    /// Forward, left (m/s), turning left (rad/s).
    pub drive: [f32; 3],
    /// How far the head is to look away from its pose: down, left, to the right shoulder, rad. All 0 once, at
    /// the end.
    pub head: Option<[f32; 3]>,
    /// The same of the body's height, m.
    pub height: Option<f32>,
    pub presses: Presses,
    /// The button to talk went down or up.
    pub talks: Option<bool>,
    pub rumble: Option<GamepadHapticPulse>,
    /// A button was pressed for a duck out of sight: it does nothing.
    pub is_unheard: bool,
}

const TICK: GamepadHapticPulse = GamepadHapticPulse { left: 0.25, right: 0.3, sharpness: 0.6, duration_s: 0.04 };
const TAP: GamepadHapticPulse = GamepadHapticPulse { left: 0.4, right: 0.4, sharpness: 0.3, duration_s: 0.07 };
const JOLT: GamepadHapticPulse = GamepadHapticPulse { left: 1., right: 1., sharpness: 0.9, duration_s: 0.22 };

/// The pulses still to come. What finds no room is not missed.
#[derive(Clone, Copy, Debug, Default)]
struct Rumble([Option<(f64, GamepadHapticPulse)>; 4]);

impl Rumble {
    fn add(&mut self, at: f64, pulse: GamepadHapticPulse) {
        if let Some(free) = self.0.iter_mut().find(|slot| slot.is_none()) {
            *free = Some((at, pulse));
        }
    }

    fn take_due(&mut self, now: f64) -> Option<GamepadHapticPulse> {
        self.0.iter_mut().find_map(|slot| slot.take_if(|(at, _)| now >= *at)).map(|(_, pulse)| pulse)
    }

    fn is_silent(&self) -> bool {
        self.0.iter().all(Option::is_none)
    }
}

/// The pad as it was in the last frame.
#[derive(Clone, Copy, Debug)]
struct Seen {
    since: f64,
    presses: [u16; button::COUNT],
    down: u32,
}

/// Places in [`Controller::axes`], all of them -1 to 1: the walk as in [`Wish::drive`], then the head's as in
/// [`Wish::head`], then the height.
const DOWN: usize = 3;
const LEFT: usize = 4;
const ROLL: usize = 5;
const RAISED: usize = 6;
const AXES: usize = 7;

#[derive(Clone, Copy, Debug)]
pub struct Controller {
    at: f64,
    seen: Option<Seen>,
    duck: Option<(DuckSource, Option<u32>)>,
    axes: [f32; AXES],
    /// The sticks were at rest since the pad or the duck came, or since the last stop.
    is_armed: bool,
    was_alarmed: bool,
    talks: bool,
    pub gear: u8,
    wiggles_until: f64,
    /// The head and the height were moved, and not yet put back; and when they are told next.
    moved: [bool; 2],
    pose_due: f64,
    rumble: Rumble,
}
const _: () = assert!(size_of::<Controller>() <= 320 && !std::mem::needs_drop::<Controller>());

impl Default for Controller {
    fn default() -> Self {
        Self {
            at: 0., seen: None, duck: None, axes: [0.; AXES], is_armed: false, was_alarmed: false, talks: false, gear: 1,
            wiggles_until: 0., moved: [false; 2], pose_due: 0., rumble: Rumble::default(),
        }
    }
}

impl Controller {
    /// Nothing moves any more, until the sticks were let go.
    fn halt(&mut self) {
        (self.axes, self.is_armed, self.wiggles_until) = ([0.; AXES], false, 0.);
    }

    /// The sticks move the head or the height of the body.
    pub fn is_posing(&self) -> bool {
        self.axes[DOWN..] != [0.; AXES - DOWN]
    }

    /// Where the sticks want the axes.
    fn aims(pad: &GamepadState, down: u32) -> [f32; AXES] {
        let ([lx, ly], [rx, ry]) = (stick(pad.left_stick), stick(pad.right_stick));
        let tilt = trigger(pad.right_trigger) - trigger(pad.left_trigger);
        if down & bit(button::LEFT_SHOULDER) != 0 {
            [0., 0., 0., -ly, -lx, (rx + tilt).clamp(-1., 1.), ry]
        } else {
            [ly, -lx, -rx, -ry, 0., tilt, 0.]
        }
    }

    /// One frame. `pad` is `None` without a controller.
    pub fn tick(&mut self, pad: Option<&GamepadState>, duck: Duck, now: f64) -> Wish {
        let seconds = (now - std::mem::replace(&mut self.at, now)).clamp(0., 0.1) as f32;
        let mut wish = Wish::default();
        if self.duck.replace(duck.id) != Some(duck.id) {
            // Nothing that was asked of another one counts for this one.
            self.halt();
            self.moved = [false; 2];
        }
        if !duck.is_ready || !duck.is_seen {
            self.halt();
        }
        let mut aims = [0.; AXES];
        if let Some(pad) = pad {
            let held = pad.held_mask();
            if self.seen.is_none() {
                (self.is_armed, self.was_alarmed, self.rumble) = (false, duck.is_alarmed, Rumble::default());
                [GREETS, GREETS + 0.18].into_iter().for_each(|after| self.rumble.add(now + after, TAP));
            }
            let seen = self.seen.get_or_insert(Seen { since: now, presses: pad.presses, down: held });
            let pressed = pad.pressed_since(&seen.presses);
            let (down, edges, settled) = (held | pressed, pressed | held & !seen.down, now - seen.since >= SETTLES);
            (seen.presses, seen.down) = (pad.presses, held);
            let is_stop = STOP_CHORDS.iter().any(|chord| down & chord == *chord && edges & chord != 0) || settled && edges & bit(button::HOME) != 0;
            if is_stop {
                self.halt();
                wish.presses.0 = Press::EStop as u16;
                self.rumble = Rumble::default();
                [0., 0.3].into_iter().for_each(|after| self.rumble.add(now + after, JOLT));
            } else if settled && !duck.is_seen {
                wish.is_unheard = edges != 0;
            } else if settled {
                self.press(edges, down, duck.is_ready, now, &mut wish);
            }
            let talks = settled && duck.is_seen && down & bit(button::Y) != 0 && (self.talks || edges & bit(button::Y) != 0);
            self.talk(talks, &mut wish);
            let wanted = Self::aims(pad, down);
            self.is_armed |= duck.is_ready && duck.is_seen && settled && !is_stop && wanted == [0.; AXES];
            if self.is_armed {
                aims = wanted;
            }
            if duck.is_alarmed && !self.was_alarmed && self.rumble.is_silent() {
                self.rumble.add(now, JOLT);
            }
            self.was_alarmed = duck.is_alarmed;
            wish.rumble = self.rumble.take_due(now);
        } else {
            (self.seen, self.is_armed) = (None, false);
            self.talk(false, &mut wish);
        }
        (0..AXES).for_each(|i| self.axes[i] = follow(self.axes[i], aims[i], seconds));
        let top = top_speeds(duck.id.0, self.gear);
        wish.drive = std::array::from_fn(|i| self.axes[i] * top[i]);
        // A stopped duck takes no pose: the way back to rest is told once it is started again.
        if duck.is_ready && duck.is_seen && !wish.presses.has(Press::EStop) {
            self.pose(now, &mut wish);
        }
        wish
    }

    fn talk(&mut self, talks: bool, wish: &mut Wish) {
        if talks != std::mem::replace(&mut self.talks, talks) {
            wish.talks = Some(talks);
        }
    }

    fn press(&mut self, edges: u32, down: u32, is_ready: bool, now: f64, wish: &mut Wish) {
        let has_lb = down & bit(button::LEFT_SHOULDER) != 0;
        for (button, alone, with_lb) in Press::KEYS {
            // Start with Select is on its way to the emergency stop.
            if edges & bit(button) != 0 && !(button == button::START && down & bit(button::SELECT) != 0) {
                wish.presses.0 |= if has_lb { with_lb } else { alone } as u16;
            }
        }
        let has = |press| wish.presses.has(press);
        if has(Press::Halt) {
            self.halt();
        }
        if is_ready && (has(Press::Emote) || has(Press::EmoteBefore) || has(Press::EmoteAfter)) {
            self.wiggles_until = now + WIGGLE_S;
        }
        let mut ticks = u8::from(wish.presses != Presses::default());
        if has(Press::Gear) {
            self.gear = (self.gear + 1) % 3;
            ticks = self.gear + 1;
        }
        (0..ticks).for_each(|i| self.rumble.add(now + 0.12 * f64::from(i), TICK));
    }

    /// The pose again and again while it is away from rest, and the rest once.
    fn pose(&mut self, now: f64, wish: &mut Wish) {
        let left_s = (self.wiggles_until - now).max(0.) as f32;
        let wiggle = WIGGLE * (left_s / WIGGLE_S as f32) * (std::f32::consts::TAU * WIGGLE_HZ * left_s).sin();
        let head = [self.axes[DOWN] * LOOK[0], self.axes[LEFT] * LOOK[1], self.axes[ROLL] * LOOK[2] + wiggle];
        let height = self.axes[RAISED] * HEIGHT[usize::from(self.axes[RAISED] > 0.)];
        let moves = [head != [0.; 3] || left_s > 0., height != 0.];
        let is_due = now >= self.pose_due;
        if moves[0] && is_due || self.moved[0] && !moves[0] {
            wish.head = Some(head);
        }
        if moves[1] && is_due || self.moved[1] && !moves[1] {
            wish.height = Some(height);
        }
        if is_due && moves != [false; 2] {
            self.pose_due = now + POSE_EVERY;
        }
        self.moved = moves;
    }

    fn glance(&self, pad: Option<&GamepadState>) -> Glance {
        let Some(pad) = pad else { return Glance { gear: self.gear, ..Glance::default() } };
        let coarse = |v: f32| (v.clamp(-1., 1.) * GLANCE_STEPS).round() as i8;
        let sticks = [pad.left_stick.x, pad.left_stick.y, pad.right_stick.x, pad.right_stick.y].map(coarse);
        Glance { sticks, press: pad.held_mask() != 0, on: true, gear: self.gear }
    }
}

/// The name without what every controller has in its name, and short enough for the screen.
fn short_name(name: &str) -> String {
    let name = name.trim();
    let name = [" Wireless Controller", " Controller"].into_iter().find_map(|end| name.strip_suffix(end)).unwrap_or(name);
    match name.chars().count() {
        0 => "Controller".into(),
        _ if name == "<nil>" => "Controller".into(),
        0..=14 => name.into(),
        _ => name.chars().take(13).chain(['…']).collect(),
    }
}

/// The controller in use, out of those that are connected.
#[derive(Default)]
pub struct Pad {
    pub controller: Controller,
    /// The list of devices is still as it was when one was chosen.
    pub is_listed: bool,
    /// What each control does is shown.
    pub shows_keys: bool,
    devices: usize,
    chosen: Option<(usize, LiveId)>,
    name: String,
    emote: usize,
    glance: Glance,
}

impl Pad {
    /// The head or the height of the body is the controller's now. The robot's own search would end with the next pose, so it does not begin.
    pub fn holds(&self, command: UiCmd) -> bool {
        let [head, height] = self.controller.moved;
        match command.unscoped() {
            UiCmd::Head(_) => head,
            UiCmd::BodyPose(_) => height,
            UiCmd::WakeScan => head || height,
            _ => false,
        }
    }

    /// Stays with the one in use. One with motors goes first: the same Xbox pad can be listed a second time as
    /// a raw device, which has none.
    fn choose(&mut self, cx: &mut Cx) {
        let infos = cx.game_input_infos();
        self.devices = cx.game_input_states().len();
        let used = self.chosen.map(|(_, id)| id);
        let mut best: Option<((bool, bool), usize, LiveId)> = None;
        for i in 0..self.devices {
            if !matches!(cx.game_input_state(i), Some(GameInputState::Gamepad(_))) {
                continue;
            }
            let id = infos.get(i).map_or(LiveId(0), |info| info.id);
            let rank = (!cx.gamepad_haptic_capabilities(id).handles, used != Some(id));
            if best.is_none_or(|(least, ..)| rank < least) {
                best = Some((rank, i, id));
            }
        }
        self.chosen = best.map(|(_, i, id)| (i, id));
        if self.chosen.map(|(_, id)| id) != used {
            self.controller.seen = None;
        }
        self.name = self.chosen.map_or_else(String::new, |(i, _)| short_name(infos.get(i).map_or("", |info| &info.name)));
        self.is_listed = true;
    }

    fn tick(&mut self, cx: &mut Cx, duck: Duck, now: f64) -> Wish {
        if !self.is_listed || cx.game_input_states().len() != self.devices {
            self.choose(cx);
        }
        let pad = self.chosen.and_then(|(i, _)| match cx.game_input_state(i) {
            Some(GameInputState::Gamepad(pad)) => Some(pad),
            _ => None,
        });
        let wish = self.controller.tick(pad, duck, now);
        self.glance = self.controller.glance(pad);
        if let (Some(pulse), Some((_, id))) = (wish.rumble, self.chosen) {
            cx.gamepad_haptic_pulse(id, pulse);
        }
        wish
    }
}

impl App {
    /// Does what the controller wants in this frame. Call it before [`App::drive`], which tells the duck to walk.
    pub(crate) fn run_pad(&mut self, cx: &mut Cx, now: f64) {
        let duck = self.shown;
        let is_there = duck.source == DuckSource::Sim || duck.connected;
        let is_seen = !self.is_duck_hidden();
        let wish = self.pad.tick(cx, Duck {
            id: (duck.source, duck.connected.then_some(duck.session)),
            is_ready: is_there && is_seen && duck.mode.has_torque() && !self.is_stopped(),
            is_alarmed: is_there && (duck.fallen || duck.mode == DuckMode::EmergencyStop || duck.notice == Notice::ServoFault),
            is_seen,
        }, now);
        self.hands.stick = wish.drive;
        if wish.is_unheard {
            self.own_notice = "The controller waits while you train. Go back to Live to drive; its E-STOP works here too.".into();
        }
        for press in wish.presses.iter() {
            self.obey_pad(cx, press, is_there);
        }
        match wish.talks {
            Some(true) if self.ai.ears.mic != Mic::Held => self.listen(cx, Mic::Held),
            Some(false) if self.ai.ears.mic == Mic::Held => self.listen(cx, Mic::Off),
            _ => {}
        }
        // Both go on from where the sliders are, and back to there.
        if let Some([down, left, roll]) = wish.head {
            let roll = if duck.is_bridge { 0. } else { roll };
            let away = for_body(look(left, down, roll), duck.is_stock_body);
            let head = clamped(std::array::from_fn(|i| self.slider(cx, i).to_radians() + away[i]));
            self.pass(UiCmd::Head(head));
            self.rest_at(UiCmd::Head(head));
        }
        if let Some(height) = wish.height.filter(|_| !duck.is_bridge && !self.ai.companion.is_docked()) {
            let height = (self.slider(cx, 4) * 1e-3 + height).clamp(-HEIGHT[0], HEIGHT[1]);
            let body = UiCmd::BodyPose([height, self.slider(cx, 5).to_radians(), self.slider(cx, 6).to_radians()]);
            self.pass(body);
            self.rest_at(body);
        }
        let glance = self.pad.glance;
        if let Some(mut sticks) = self.ui.widget(cx, ids!(pad_sticks)).borrow_mut::<DuckPadSticks>() {
            sticks.show(cx, glance);
        }
    }

    pub(crate) fn show_pad(&mut self, cx: &mut Cx) {
        let name = if self.pad.chosen.is_some() { self.pad.name.as_str() } else { "No controller" };
        let open = self.ui.button(cx, ids!(pad_open));
        open.set_text(cx, name);
        open.set_active(cx, self.pad.shows_keys);
        self.ui.view(cx, ids!(pad_card)).set_visible(cx, self.pad.shows_keys);
    }

    fn obey_pad(&mut self, cx: &mut Cx, press: Press, is_there: bool) {
        // The stop is told at once, and a robot without a link is told of it first when it answers.
        if !is_there && !matches!(press, Press::EStop | Press::Gear | Press::Idle | Press::Lights) {
            self.own_notice = "No robot is connected.".into();
            return;
        }
        let duck = self.shown;
        match press {
            Press::EStop => self.emergency_stop(),
            Press::Stand => self.get_up(cx, Goal::Stand),
            Press::Halt if self.ai.companion.is_animated() => self.toggle_animate(),
            Press::Halt if self.hands.drives || duck.mode == DuckMode::Walk => {
                self.ai.stop_walking("the operator stopped it");
                self.send(UiCmd::Drive(Stick::now([0.; 3], duck.session)));
            }
            Press::Halt if can_do(SkillRequest::SitToggle, &duck) => self.send(UiCmd::Skill(SkillRequest::SitToggle)),
            Press::Halt => {}
            Press::Emote => self.play_emote(0),
            Press::EmoteBefore => self.play_emote(EMOTIONS.len() - 1),
            Press::EmoteAfter => self.play_emote(1),
            Press::Quack => self.quack(),
            Press::Gear => self.own_notice = format!("Controller speed: {}.", GEAR_NAMES[usize::from(self.pad.controller.gear)]),
            Press::Centre => {
                self.centre(cx);
                // In the desk mode the body stays as it is.
                let parts: &[usize] = if self.ai.companion.is_docked() { &[0, 7] } else { &[0, 4, 7] };
                parts.iter().for_each(|first| self.send_pose(cx, *first));
            }
            Press::Idle => {
                let idle = if self.ai.companion.idle == Idle::Full { Idle::Still } else { Idle::Full };
                self.set_idle(idle);
                self.own_notice = if idle == Idle::Full { "It lives by itself." } else { "It keeps still by itself." }.into();
            }
            Press::Lamp => {
                let next = (lamp_index(self.own_lamp.map_or(duck.flashlight_rgb, |(own, _)| own)) + 1) % LAMP.len();
                self.ui.segmented_control(cx, ids!(lamp)).set_selected(cx, next);
                self.set_lamp(LAMP[next]);
            }
            Press::Lights => {
                let all = HomeOrder::Set { target: String::new(), action: Action::Toggle, level: None, color: None };
                let told = self.ai.home.as_mut().map_or_else(|| Err("The smart home did not start.".into()), |home| home.order(&all));
                self.own_notice = told.unwrap_or_else(|why| why);
            }
            // After a stop it only takes that back; the next press stands the duck up.
            Press::Power if self.needs_resume() => self.get_up(cx, Goal::Hold),
            Press::Power if self.hands.drives || duck.mode == DuckMode::Walk => self.own_notice = "It walks: let go of the sticks before you relax it.".into(),
            Press::Power if duck.mode == DuckMode::Stand => self.take_over(UiCmd::Relax),
            Press::Power => self.get_up(cx, Goal::Stand),
        }
    }

    /// Plays the emote that many places after the last one. A robot has no moods: it quacks and shakes its head.
    fn play_emote(&mut self, further: usize) {
        self.pad.emote = (self.pad.emote + further) % EMOTIONS.len();
        let (_, emotion, call) = EMOTIONS[self.pad.emote];
        match self.source {
            DuckSource::Sim => self.express(emotion, call),
            DuckSource::LiveLink => self.quack(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_alloc::measured;
    use crate::types::DuckSnapshot;
    use crate::Hands;
    use makepad_widgets::makepad_platform::event::game_input::PressLatch;

    const FRAME: f64 = 1. / 60.;
    const SIM: Duck = Duck { id: (DuckSource::Sim, None), is_ready: true, is_alarmed: false, is_seen: true };

    struct Rig {
        controller: Controller,
        pad: GamepadState,
        duck: Duck,
        now: f64,
    }

    impl Rig {
        /// A pad that was connected and left alone for a while.
        fn new() -> Self {
            let mut rig = Self { controller: Controller::default(), pad: GamepadState::default(), duck: SIM, now: 10. };
            rig.run(2.);
            assert!(rig.controller.is_armed && rig.controller.rumble.is_silent());
            rig
        }

        fn tick(&mut self) -> Wish {
            self.now += FRAME;
            self.controller.tick(Some(&self.pad), self.duck, self.now)
        }

        fn run(&mut self, seconds: f64) -> Wish {
            (0..(seconds / FRAME) as usize).fold(Wish::default(), |_, _| self.tick())
        }

        /// As the platform tells of it: the value, and one press more.
        fn set(&mut self, buttons: &[usize], on: bool) {
            for &button in buttons {
                *self.pad.button_mut(button).unwrap() = f32::from(u8::from(on));
                self.pad.presses[button] = self.pad.presses[button].wrapping_add(u16::from(on));
            }
        }

        fn tap(&mut self, buttons: &[usize]) -> Wish {
            self.set(buttons, true);
            let wish = self.tick();
            self.set(buttons, false);
            self.tick();
            wish
        }

        fn presses(&mut self, buttons: &[usize]) -> Vec<Press> {
            self.tap(buttons).presses.iter().collect()
        }
    }

    #[test]
    fn a_stick_is_dead_in_the_middle_and_fine_near_it() {
        for v in [vec2f(0., 0.), vec2f(0.08, -0.08), vec2f(0., DEAD - 0.001), vec2f(f32::NAN, 1.), vec2f(f32::INFINITY, 0.)] {
            assert_eq!(stick(v), [0.; 2], "{v:?}");
        }
        assert!(stick(vec2f(0., DEAD + 0.001))[1] < 0.001, "it begins without a jump");
        assert!(stick(vec2f(0.5, 0.))[0] < 0.25 && (stick(vec2f(-1., 0.))[0] + 1.).abs() < 1e-6);
        let [x, y] = stick(vec2f(1., 1.));
        assert!((x.hypot(y) - 1.).abs() < 1e-6 && x == y, "a corner is no faster");
        let mut last = 0.;
        for i in 0..=100 {
            let now = stick(vec2f(i as f32 / 100., 0.))[0];
            assert!(now >= last && now <= 1.);
            last = now;
        }
        assert_eq!([trigger(0.05), trigger(f32::NAN), trigger(1.), trigger(2.)], [0., 0., 1., 1.]);
    }

    #[test]
    fn the_duck_speeds_up_smoothly_and_never_beyond_the_keys() {
        let mut rig = Rig::new();
        rig.pad.left_stick = vec2f(0., 1.);
        let mut last = 0.;
        for _ in 0..60 {
            let [ahead, ..] = rig.tick().drive;
            assert!(ahead >= last && ahead - last <= SIM_SPEEDS[0] * RISES * FRAME as f32 * 1.001);
            last = ahead;
        }
        assert!((last - top_speeds(DuckSource::Sim, 1)[0]).abs() < 1e-6);
        for source in [DuckSource::Sim, DuckSource::LiveLink] {
            let most = if source == DuckSource::Sim { SIM_SPEEDS } else { LIVE_SPEEDS };
            assert_eq!(top_speeds(source, 2), most);
            (0..2).for_each(|gear| (0..3).for_each(|i| assert!(top_speeds(source, gear)[i] <= most[i])));
        }
        // Left and turning left are positive for the duck, and the stick's right is positive.
        (rig.pad.left_stick, rig.pad.right_stick) = (vec2f(1., 0.), vec2f(1., 0.));
        let [ahead, left, turn] = rig.run(1.).drive;
        assert!(ahead == 0. && left < 0. && turn < 0.);
    }

    #[test]
    fn a_duck_out_of_sight_obeys_the_emergency_stop_alone() {
        let mut rig = Rig::new();
        (rig.pad.left_stick, rig.pad.right_stick) = (vec2f(0., 1.), vec2f(0., 1.));
        assert!(rig.run(1.).drive[0] > 0. && rig.controller.is_posing());
        rig.set(&[button::Y], true);
        assert_eq!(rig.tick().talks, Some(true));
        rig.duck = Duck { is_ready: false, is_seen: false, ..SIM };
        let wish = rig.tick();
        assert_eq!((wish.drive, wish.head, wish.height, wish.talks), ([0.; 3], None, None, Some(false)), "at once");
        assert!(!rig.controller.is_posing());
        let gear = rig.controller.gear;
        for key in [button::A, button::B, button::X, button::START, button::DPAD_UP, button::RIGHT_SHOULDER] {
            let wish = rig.tap(&[key]);
            assert!(wish.presses == Presses::default() && wish.is_unheard, "button {key}");
        }
        assert_eq!(rig.controller.gear, gear);
        assert_eq!(rig.presses(&[button::HOME]), [Press::EStop]);
        assert_eq!(rig.presses(&[button::SELECT, button::START]), [Press::EStop]);
        // Back in sight, a stick that was held all along must be let go of first.
        rig.duck = SIM;
        assert_eq!(rig.run(1.).drive, [0.; 3]);
        (rig.pad.left_stick, rig.pad.right_stick) = (vec2f(0., 0.), vec2f(0., 0.));
        rig.tick();
        rig.pad.left_stick = vec2f(0., 1.);
        assert!(rig.run(1.).drive[0] > 0.);
    }

    #[test]
    fn a_stick_let_go_and_a_pad_that_is_gone_both_stop_the_duck_once_and_for_good() {
        for is_gone in [false, true] {
            let mut rig = Rig::new();
            let mut hands = Hands::default();
            rig.pad.left_stick = vec2f(0., 1.);
            hands.stick = rig.run(1.).drive;
            assert!(hands.is_driving() && hands.drive(rig.now, DuckSource::Sim).is_some());
            let mut told = Vec::new();
            for _ in 0..30 {
                rig.now += FRAME;
                let rest = GamepadState::default();
                hands.stick = rig.controller.tick((!is_gone).then_some(&rest), SIM, rig.now).drive;
                told.extend(hands.drive(rig.now, DuckSource::Sim).map(|stick| stick.speeds[0]));
            }
            assert_eq!((told.last(), told.iter().filter(|speed| **speed == 0.).count()), (Some(&0.), 1), "{told:?}");
            assert!(told.is_sorted_by(|a, b| a >= b) && !hands.is_driving());
        }
    }

    #[test]
    fn a_held_key_goes_before_the_stick() {
        let mut hands = Hands { stick: [0.1, 0., 0.], ..Hands::default() };
        let speeds = |hands: &mut Hands, at| hands.drive(at, DuckSource::Sim).unwrap().speeds;
        assert_eq!(speeds(&mut hands, 1.), [0.1, 0., 0.]);
        hands.keys = 0b10;
        assert_eq!(speeds(&mut hands, 2.), [-SIM_SPEEDS[0], 0., 0.]);
        // Another session of the robot: nothing held counts.
        assert!(hands.follow(&DuckSnapshot { session: 3, ..DuckSnapshot::new(DuckSource::Sim) }) && !hands.is_driving());
    }

    #[test]
    fn a_pad_at_rest_wishes_for_nothing() {
        let mut rig = Rig::new();
        rig.pad.left_stick = vec2f(0.05, -0.06);
        for _ in 0..600 {
            assert_eq!(rig.tick(), Wish::default());
        }
        assert!((0..600).all(|i| rig.controller.tick(None, SIM, rig.now + f64::from(i) * FRAME) == Wish::default()));
    }

    #[test]
    fn a_tap_between_two_frames_is_one_press() {
        let mut rig = Rig::new();
        // Down and up again before anybody looked: only the count tells.
        rig.set(&[button::A], true);
        rig.set(&[button::A], false);
        assert_eq!(rig.tick().presses.iter().collect::<Vec<_>>(), [Press::Stand]);
        assert_eq!(rig.tick().presses, Presses::default());
        // The same through the platform's latch, which holds the tap for a frame.
        let mut latch = PressLatch::default();
        let mut presses = 0;
        for frame in 0..6 {
            if frame == 2 {
                rig.set(&[button::A], true);
                rig.set(&[button::A], false);
            }
            let truth = GameInputState::Gamepad(rig.pad.clone());
            let GameInputState::Gamepad(view) = latch.view(&truth) else { unreachable!() };
            rig.now += FRAME;
            presses += rig.controller.tick(Some(&view), SIM, rig.now).presses.iter().count();
            latch.frame_end(&truth);
        }
        assert_eq!(presses, 1);
        // A button that stays down is no second press.
        rig.set(&[button::X], true);
        assert!(rig.tick().presses.has(Press::Emote));
        assert_eq!(rig.run(1.).presses, Presses::default());
    }

    #[test]
    fn every_button_does_what_the_card_says() {
        let mut rig = Rig::new();
        for (button, alone, with_lb) in Press::KEYS {
            assert_eq!(rig.presses(&[button]), [alone]);
            assert_eq!(rig.presses(&[button::LEFT_SHOULDER, button]), [with_lb]);
        }
        rig.set(&[button::Y], true);
        assert_eq!((rig.tick().talks, rig.tick().talks), (Some(true), None));
        rig.set(&[button::Y], false);
        assert_eq!((rig.tick().talks, rig.tick().talks), (Some(false), None));
        // A pad that goes away while somebody talks closes the microphone.
        rig.set(&[button::Y], true);
        rig.tick();
        assert_eq!(rig.controller.tick(None, SIM, rig.now).talks, Some(false));
    }

    #[test]
    fn an_emergency_stop_is_at_once_and_holds_until_the_sticks_were_let_go() {
        for chord in [&[button::SELECT, button::START][..], &[button::LEFT_THUMB, button::RIGHT_THUMB], &[button::HOME]] {
            let mut rig = Rig::new();
            rig.pad.left_stick = vec2f(0., 1.);
            rig.pad.right_stick = vec2f(0., 1.);
            assert!(rig.run(1.).drive[0] > 0.);
            rig.set(chord, true);
            let wish = rig.tick();
            assert_eq!((wish.presses, wish.drive, wish.rumble), (Presses(Press::EStop as u16), [0.; 3], Some(JOLT)), "{chord:?}");
            // The screen stops the duck; the alarm that follows is the same one.
            (rig.duck.is_ready, rig.duck.is_alarmed) = (false, true);
            let jolts = (0..60).filter(|_| { let wish = rig.tick(); assert_eq!((wish.drive, wish.head, wish.presses), ([0.; 3], None, Presses::default())); wish.rumble.is_some() }).count();
            assert_eq!(jolts, 1, "the second half of the confirmation");
            // Started again with the stick still pushed: it stands, with its head back in the middle.
            (rig.duck.is_ready, rig.duck.is_alarmed) = (true, false);
            assert_eq!(rig.tick().head, Some([0.; 3]));
            assert_eq!(rig.run(1.).drive, [0.; 3]);
            (rig.pad.left_stick, rig.pad.right_stick) = Default::default();
            rig.tick();
            rig.pad.left_stick = vec2f(0., 1.);
            assert!(rig.run(1.).drive[0] > 0.);
        }
    }

    #[test]
    fn half_a_chord_stops_nothing() {
        let mut rig = Rig::new();
        for button in [button::SELECT, button::LEFT_THUMB, button::RIGHT_THUMB] {
            assert_eq!(rig.presses(&[button]), []);
        }
        // Select first, then Start: the stop, and not the power.
        rig.set(&[button::SELECT], true);
        rig.tick();
        assert_eq!(rig.presses(&[button::START]), [Press::EStop]);
    }

    #[test]
    fn the_button_that_woke_the_pad_and_a_stick_held_then_do_nothing() {
        let mut rig = Rig::new();
        rig.controller.tick(None, SIM, rig.now);
        // It is listed at rest first, and then tells what is held.
        rig.pad = GamepadState::default();
        rig.tick();
        rig.set(&[button::HOME, button::A], true);
        rig.pad.left_stick = vec2f(0., 1.);
        let mut pulses = Vec::new();
        for _ in 0..90 {
            let wish = rig.tick();
            assert_eq!((wish.drive, wish.presses), ([0.; 3], Presses::default()));
            pulses.extend(wish.rumble);
        }
        assert_eq!(pulses, [TAP; 2], "it is greeted twice");
        rig.set(&[button::HOME, button::A], false);
        rig.pad.left_stick = Vec2f::default();
        rig.tick();
        assert_eq!(rig.presses(&[button::HOME]), [Press::EStop]);
    }

    #[test]
    fn lb_gives_both_sticks_to_the_head() {
        let mut rig = Rig::new();
        rig.pad.left_stick = vec2f(-1., 0.);
        rig.pad.right_stick = vec2f(0., -1.);
        let wish = rig.run(1.);
        assert!(wish.drive[1] > 0. && wish.height.is_none());
        rig.set(&[button::LEFT_SHOULDER], true);
        rig.run(1.);
        let poses: Vec<_> = (0..4).map(|_| rig.tick()).filter(|wish| wish.head.is_some()).collect();
        assert!((1..4).contains(&poses.len()), "thirty times a second");
        assert!(poses.iter().all(|wish| wish.drive == [0.; 3] && wish.head == Some([0., LOOK[1], 0.]) && wish.height == Some(-HEIGHT[0])));
        // Nor does the robot's own search take the head from it.
        let mut pad = Pad { controller: std::mem::take(&mut rig.controller), ..Pad::default() };
        let held = |pad: &Pad| [UiCmd::Head([0.; 4]), UiCmd::WakeScan, UiCmd::WakeScan.scoped(1), UiCmd::Beak(0.)].map(|command| pad.holds(command));
        assert_eq!(held(&pad), [true, true, true, false]);
        rig.controller = std::mem::take(&mut pad.controller);
        assert_eq!(held(&pad), [false; 4]);
        // Let go: both go back, and are told so once.
        rig.set(&[button::LEFT_SHOULDER], false);
        (rig.pad.left_stick, rig.pad.right_stick) = Default::default();
        let after: Vec<_> = (0..60).map(|_| rig.tick()).collect();
        assert_eq!(after.iter().filter(|wish| wish.head == Some([0.; 3])).count(), 1);
        assert_eq!(after.iter().filter(|wish| wish.height == Some(0.)).count(), 1);
        assert_eq!(after.last(), Some(&Wish::default()));
        // Without it the right stick looks up, and the triggers tilt the head.
        rig.pad.right_stick = vec2f(0., 1.);
        rig.pad.left_trigger = 1.;
        rig.run(1.);
        let [down, left, roll] = (0..3).find_map(|_| rig.tick().head).unwrap();
        assert!(down < 0. && left == 0. && roll < 0.);
    }

    #[test]
    fn another_duck_is_neither_driven_nor_posed_by_what_was_held_before() {
        let mut rig = Rig::new();
        (rig.pad.left_stick, rig.pad.right_stick) = (vec2f(0., 1.), vec2f(0., 1.));
        rig.run(1.);
        for id in [(DuckSource::LiveLink, None), (DuckSource::LiveLink, Some(1)), (DuckSource::LiveLink, Some(2))] {
            rig.duck.id = id;
            for _ in 0..30 {
                let wish = rig.tick();
                assert_eq!((wish.drive, wish.head), ([0.; 3], None));
            }
        }
    }

    #[test]
    fn the_motors_tell_of_presses_gears_and_falls() {
        let mut rig = Rig::new();
        assert_eq!(rig.tap(&[button::A]).rumble, Some(TICK));
        for gear in [2, 0, 1] {
            let first = rig.tap(&[button::DPAD_UP]).rumble;
            let more = (0..60).filter(|_| rig.tick().rumble.is_some()).count();
            assert_eq!((rig.controller.gear, first, more), (gear, Some(TICK), usize::from(gear)));
        }
        rig.duck.is_alarmed = true;
        assert_eq!((rig.tick().rumble, rig.run(1.).rumble), (Some(JOLT), None), "once for a fall");
    }

    #[test]
    fn an_emote_shakes_the_head_for_a_moment_and_leaves_it_as_it_was() {
        let mut rig = Rig::new();
        rig.tap(&[button::X]);
        let rolls: Vec<_> = (0..120).filter_map(|_| rig.tick().head).map(|[down, left, roll]| { assert_eq!([down, left], [0.; 2]); roll }).collect();
        assert!(rolls.iter().any(|roll| *roll > 0.1) && rolls.iter().any(|roll| *roll < -0.1) && rolls.iter().all(|roll| roll.abs() <= WIGGLE));
        assert_eq!((rolls.last(), rig.tick().head), (Some(&0.), None));
    }

    #[test]
    fn a_tick_allocates_nothing() {
        let mut rig = Rig::new();
        rig.pad.left_stick = vec2f(0.7, 0.7);
        rig.pad.right_stick = vec2f(-0.4, 0.9);
        let allocations = measured(|| {
            for i in 0..1000 {
                rig.set(&[i % button::COUNT], i / button::COUNT % 2 == 0);
                let wish = rig.tick();
                std::hint::black_box((wish.presses.iter().count(), rig.controller.glance(Some(&rig.pad))));
            }
        });
        assert_eq!(allocations, 0);
    }

    #[test]
    fn a_name_fits_its_place() {
        let names = ["DualSense Wireless Controller", "Xbox Wireless Controller", "", "<nil>", "Wireless Controller", "Nintendo Switch Joy-Con (L/R)"];
        assert_eq!(names.map(short_name), ["DualSense", "Xbox", "Controller", "Controller", "Wireless", "Nintendo Swit…"]);
    }
}
