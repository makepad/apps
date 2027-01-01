//! Between the companion and the duck: what the duck's state means to it, and its wishes as commands.
//! It runs on the app's frames and makes steps of a fixed length out of them.
use super::animate::{Alone, Rest, STROLL};
use super::gaze::Head;
use super::play_modes::{BeatTracker, Play, BALL_RADIUS_M};
use super::{CompanionEngine, CompanionInputs, Cue, Gait, Ground, Outcome, Sighting, STEP_S};
use crate::ai::tools::{Act, Now, LIVE_WALK_MOST};
use crate::ai::voice::Direction;
use crate::daemon::tof::{direction, place, turn, sensor_m, HEAD_LINK};
use crate::link::{kind, ReflexPhase, SkillRequest};
use crate::types::{tof_is_usable, DuckSnapshot, DuckSource, FallRecoveryBadge, Motion, Notice, OperatorStop, Stick, UiCmd, TOF_NO_TARGET};
use fab_microduck::behavior::{DuckMode, StopCause};
use fab_microduck::cad::{Joint, DEFAULT_POSE};
use fab_microduck::imu::{roll_pitch_yaw, tilt};
use fab_microduck::policy_set::{JointAxisMap, PolicySlot};
use std::fmt::Write;

/// How often a walk is told again, s: well inside the duck's own deadman.
const DRIVE_EVERY: f64 = 0.05;
/// How often the lamp may change, s.
const LAMP_EVERY: f64 = 0.08;
/// A change smaller than this is not worth a command, rad, m and share.
const HEAD_LEAST: f32 = 0.003;
const BODY_LEAST: f32 = 0.0004;
const BEAK_LEAST: f32 = 0.03;
/// How long the duck does not idle after somebody posed it, or while it has something to tell, s.
const IDLE_WAITS: f64 = 6.;
/// What was seen longer ago than this is forgotten, s.
const FORGET_S: f32 = 12.;
/// How long a refusal from before a command may still stand in the duck's state, s.
const SETTLE: f64 = 0.3;
/// A robot that was called tells within this time that it looks for whoever that was, and a pause in the talk that is
/// no longer does not take its head from it, s.
const LOOKS_WITHIN: f64 = 0.5;
/// Half of what the head's camera sees to the side, and up and down, rad.
const CAMERA_RAD: [f64; 2] = [0.55, 0.45];
const CAMERA_M: f64 = 2.5;
/// What the depth sensor sees higher than this is not the ball, m.
const BALL_TOP_M: f64 = 2. * BALL_RADIUS_M as f64 + 0.03;

/// What there is to find people and the ball with. In the simulator the ball's place is known, and
/// counts while the camera has it in view.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Trackers {
    pub person: bool,
    pub ball: bool,
}

/// How the duck lives when nobody wants anything of it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Idle {
    /// Not at all, a little while after it was last talked to.
    #[default]
    Still,
    /// With its head and beak alone, and nothing else ever moves: for a desk and a charger.
    HeadOnly,
    Full,
}

/// What goes on around the duck that its state does not tell.
#[derive(Clone, Copy, Debug, Default)]
pub struct Around {
    pub listening: bool,
    pub thinking: bool,
    pub ponders: bool,
    pub speech: Option<f32>,
    pub shown: bool,
    /// How loud the microphone hears it, while it is open.
    pub loudness: Option<f32>,
    /// A tool of the model walks the duck.
    pub is_walked: bool,
    /// The duck may still object to another command, which one more would wipe out.
    pub settles: bool,
}

/// The least time between two turns to a voice, s; the head is at rest below this, rad/s; so long after that what
/// the robot hears was heard at rest too, s; and a voice is as good as ahead within this, rad.
const VOICE_SETTLES: f64 = 0.4;
const VOICE_RESTS: f32 = 0.15;
const VOICE_LAGS: f64 = 0.12;
const VOICE_OFF: f32 = 0.1;
/// Whoever talks is above it, rad.
const VOICE_UP: f32 = 0.3;

/// Let loose, a duck without torque gets Init, this much later Enable, and has so long to stand, s.
const ENABLES: f64 = 1.5;
const STANDS: f64 = 8.;
/// A duck that is let loose and does not stand for so long, without a fall, was relaxed by somebody, s.
const RELAXED: f64 = 3.;

/// How far a duck that was just let loose is with standing up.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Rouse {
    /// It stood, or nobody has let it loose.
    #[default]
    Done,
    Due,
    Init(f64),
    Enable(f64),
}

/// A kind of command that the duck may refuse from now on.
#[derive(Clone, Copy)]
struct Asked {
    at: f64,
    /// What the duck objected to before it.
    stale: Notice,
}

impl Asked {
    /// Whether the duck refused it, if `says_no`, and not something before.
    fn is_refused(&mut self, at: f64, notice: Notice, says_no: bool) -> bool {
        if notice != self.stale {
            self.stale = Notice::None;
        }
        says_no && (notice != self.stale || !self.settles(at))
    }

    fn settles(&self, at: f64) -> bool {
        at - self.at <= SETTLE
    }
}

/// What was sent last.
#[derive(Default)]
struct Sent {
    head: Option<Head>,
    body: Option<[f32; 3]>,
    beak: f32,
    /// The walk; all 0 while it stands.
    drive: [f32; 3],
    /// Since when it walks in this game.
    walk: Option<Asked>,
    /// The last kick, until the duck has had its time to object.
    kick: Option<(Asked, SkillRequest)>,
    drive_due: f64,
    lamp_due: f64,
    /// The lamp as it was before the dance.
    lamp_was: Option<[u8; 3]>,
}

#[derive(Default)]
pub struct Companion {
    pub engine: CompanionEngine,
    pub person: Option<Sighting>,
    pub ball: Option<Sighting>,
    pub trackers: Trackers,
    pub idle: Idle,
    /// The robot is plugged in.
    pub charges: bool,
    /// The lamp shows something else, and no dance lights it.
    pub lamp_is_taken: bool,
    /// What its eye sees is dark.
    pub dark: bool,
    /// Where somebody was heard or seen last, and that same not yet turned into a place: to the left and up
    /// from where the head looks, rad.
    hint: Option<Sighting>,
    toward: Option<[f32; 2]>,
    /// Somebody began to talk while it could not turn to them: where that was, and how long ago.
    onset: Option<Sighting>,
    /// When it last turned to a voice, when it last heard one, and when its neck last turned its head.
    voiced: Option<f64>,
    heard: Option<f64>,
    turned: Option<f64>,
    /// Somebody else poses or tells the duck something: until then it does not idle.
    holds_until: f64,
    stale_notice: Notice,
    /// Until then the robot's head is its own: it was just called, or looks around, or at whoever it talks with.
    robot_looks_until: f64,
    /// The robot has turned its head since it was last posed from here.
    robot_had_head: bool,
    /// How the last game ended, until it was told.
    pub ended: Option<(Play, Outcome)>,
    /// Somebody talks to it, or it answers.
    attends: bool,
    beat: BeatTracker,
    at: Option<f64>,
    owed_s: f64,
    sent: Sent,
    /// Where there is more of the room to see, and a small thing on the floor: what the map tells in this frame.
    pub frontier: Option<Sighting>,
    pub thing: Option<Sighting>,
    rouse: Rouse,
    /// Since when a duck that is let loose does not stand.
    sags: Option<f64>,
    /// Why it lives by itself no more, until it was told.
    pub gave_up: Option<&'static str>,
    /// The operator took the duck in hand, or may have: whether it gets up is theirs to say, until it stands.
    leaves_it: bool,
    /// The session in which the depth sensor has seen anything: there is one.
    has_tof: Option<u32>,
    /// What this robot said that it cannot do, in that session.
    refused: (u32, [bool; 4]),
    /// A notice already showing while the duck could not pose: not a refusal of a standing pose.
    pose_notice: Notice,
}

/// Whether the duck is balancing upright and not in a stand-up transition, so it accepts head/body/beak poses.
fn may_pose(duck: &DuckSnapshot) -> bool {
    duck.mode.is_balancing() && !duck.fallen && duck.telemetry.policy_mode.as_str() != "stand_up"
}

/// The kinds of command whose refusal ends their use.
const KINDS: [u8; 4] = [kind::HEAD, kind::BODY_POSE, kind::BEAK, kind::FLASHLIGHT];

impl Companion {
    pub fn begin(&mut self, play: Play) {
        self.ended = None;
        (self.sent.walk, self.sent.kick) = (None, None);
        self.engine.play(play);
    }

    /// Only its head and its beak may move, whoever asks.
    pub fn is_docked(&self) -> bool {
        self.charges || self.idle == Idle::HeadOnly
    }

    /// It may walk about by itself, and do what takes its legs.
    pub fn may_roam(&self) -> bool {
        self.idle == Idle::Full && !self.charges
    }

    pub fn is_animated(&self) -> bool {
        self.engine.animated().is_some()
    }

    /// The operator lets the duck loose: it looks around, walks about and plays by itself. A duck without torque is
    /// made to stand for it, so this is never asked but by a hand on the button. It takes no stop back.
    pub fn animate(&mut self, now: &Now) -> Result<(), &'static str> {
        let duck = now.duck;
        if duck.source == DuckSource::LiveLink && !duck.connected {
            return Err("Animate needs a robot: none is connected.");
        }
        if now.stopped || duck.operator_stop != OperatorStop::None || is_stopped(duck) {
            return Err("The duck is stopped. Click Get Up or Resume first, then Animate.");
        }
        let seed = (now.at * 1e3) as u64 ^ duck.step.rotate_left(16);
        self.engine.animate(Some((seed ^ seed >> 32) as u32));
        (self.rouse, self.sags, self.gave_up, self.leaves_it) = (Rouse::Due, None, None, false);
        (self.sent.walk, self.sent.kick, self.holds_until) = (None, None, now.at);
        Ok(())
    }

    /// The duck is not let loose any more. Returns whether it was walking: it must be told to stand.
    pub fn end_animate(&mut self) -> bool {
        if !self.is_animated() {
            return false;
        }
        let was_playing = self.engine.playing().is_some() && !self.engine.plays_alone();
        self.engine.animate(None);
        (self.rouse, self.sags) = (Rouse::Done, None);
        !was_playing && self.halts()
    }

    /// What the duck does by itself, for the screen. Nothing unless it is let loose.
    pub fn tell_animate(&self, out: &mut String) {
        let Some(animate) = self.engine.animated() else { return };
        out.push_str(if self.may_roam() { "Animate" } else { "Animate (head-only): legs are held still." });
        if let Some(idea) = animate.chosen() {
            let _ = write!(out, " · AI chose: {}", idea.name());
        }
        let _ = write!(out, " · {}", animate.words());
    }

    /// Makes a duck stand that was just let loose, and sees to it that one which somebody relaxed is left so.
    /// Returns whether it is not ready to live yet.
    fn rouse(&mut self, now: &Now, acts: &mut Vec<Act>) -> bool {
        let duck = now.duck;
        if !self.is_animated() || !self.may_roam() || duck.is_bridge {
            self.sags = None;
            return false;
        }
        if duck.mode.is_balancing() {
            (self.rouse, self.sags) = (Rouse::Done, None);
            return false;
        }
        // Getting up after a fall is asked for elsewhere, and in a hand or while the operator drives nothing is.
        if duck.fallen || duck.picked_up || duck.recovery.is_getting_up() || runs_skill(duck) || now.hands {
            self.sags = None;
            return false;
        }
        match self.rouse {
            Rouse::Due => {
                self.rouse = Rouse::Init(now.at);
                acts.push(Act::Send(UiCmd::Init));
            }
            Rouse::Init(at) if now.at - at >= ENABLES => {
                self.rouse = Rouse::Enable(now.at);
                acts.push(Act::Send(UiCmd::Enable));
            }
            Rouse::Enable(at) if now.at - at >= STANDS => self.give_up("Animate is off: the duck does not stand up. Look at it, then click Get Up."),
            Rouse::Done if now.at - *self.sags.get_or_insert(now.at) >= RELAXED => self.give_up("Animate is off: the duck does not stand any more."),
            _ => {}
        }
        true
    }

    fn give_up(&mut self, why: &'static str) {
        self.end_animate();
        self.gave_up = Some(why);
    }

    /// Somebody talks there: it turns to them at once, and after them if somebody else goes on.
    ///
    /// The robot's sound comes a tenth of a second after the pose of its head. While the head turns, a voice seems
    /// to move the other way, and a duck that ran after that would shake its head at whoever talks. So between two
    /// turns the head comes to rest, and what is right before it already is no reason for another. Whoever begins
    /// meanwhile is not forgotten: the next voice that it can place is theirs, and without one it turns to where they
    /// seemed to be.
    pub fn hear_voice(&mut self, from: Direction, now: &Now) {
        if !from.left.is_finite() {
            return;
        }
        self.heard = Some(now.at);
        self.note_turn(now);
        let since = |last: Option<f64>| last.map_or(f64::INFINITY, |last| now.at - last);
        // Its legs may turn it for long, as in a walk, and it looks at whoever talks all the same. What its own neck
        // does is over soon, and always waited for.
        let stands = now.duck.body_imu.gyro_rad_s[2].abs() < VOICE_RESTS || since(self.voiced) >= 2. * VOICE_SETTLES;
        if since(self.voiced) < VOICE_SETTLES || since(self.turned) < VOICE_LAGS || !stands {
            if from.is_onset {
                let age_s = self.onset.map_or(0., |onset| onset.age_s);
                self.onset = Some(Sighting { at: toward(now.duck, [from.left, VOICE_UP]), age_s });
            }
            return;
        }
        let is_onset = self.onset.take().is_some() || from.is_onset;
        if !is_onset && from.left.abs() < VOICE_OFF {
            // Still the same one: they are not forgotten while they talk.
            if let Some(hint) = &mut self.hint {
                hint.age_s = 0.;
            }
            return;
        }
        self.voiced = Some(now.at);
        self.look_toward(from.left, VOICE_UP);
    }

    /// Notes whether its neck turns its head now.
    fn note_turn(&mut self, now: &Now) {
        if now.duck.servo_health[Joint::HeadYaw as usize].vel_rad_s.abs() >= VOICE_RESTS {
            self.turned = Some(now.at);
        }
    }

    /// Whether somebody talks, or did so just now: it still looks there.
    pub fn hears_voice(&self, at: f64) -> bool {
        self.heard.is_some_and(|heard| at - heard < f64::from(super::HINT_S))
    }

    /// The robot was called and looks for whoever that was with its own eyes: a pose now would end that.
    pub fn yield_to_robot(&mut self, at: f64) {
        self.robot_looks_until = at + LOOKS_WITHIN;
    }

    /// Whether the robot's own eyes lead its head now. A game needs the head itself, so it has it back after the search.
    fn robot_looks(&mut self, duck: &DuckSnapshot, around: &Around, at: f64) -> bool {
        let talks = around.listening || around.thinking || around.speech.is_some();
        let looks = duck.face_reflex.is_some_and(|reflex| match reflex.phase {
            ReflexPhase::WakeVerify | ReflexPhase::Scanning => true,
            ReflexPhase::Tracking => (reflex.lip_talking || talks) && self.engine.playing().is_none(),
            ReflexPhase::Idle => false,
        });
        if looks {
            self.yield_to_robot(at);
        }
        at < self.robot_looks_until
    }

    /// Turns to somebody that far to the left of and above where the head looks, rad.
    pub fn look_toward(&mut self, left: f32, up: f32) {
        self.toward = Some([left, up]).filter(|to| to.iter().all(|v| v.is_finite()));
    }

    /// The operator poses it: its idle life waits a while.
    pub fn hold_idle(&mut self, at: f64) {
        self.holds_until = at + IDLE_WAITS;
    }

    /// Nobody wants anything of it: what it does now it does by itself.
    pub fn idles(&self) -> bool {
        self.engine.never_rests && !self.attends && (self.engine.playing().is_none() || self.engine.plays_alone())
    }

    /// Ends the game. Returns whether the duck was walking for it: it must be told to stand.
    pub fn stop(&mut self) -> bool {
        self.ended = self.engine.stop(Outcome::Stopped).or(self.ended);
        self.halts()
    }

    /// Whether it was told to walk, which is over now.
    fn halts(&mut self) -> bool {
        std::mem::take(&mut self.sent.drive) != [0.; 3]
    }

    /// Whether the duck may still object to a kick: another command now would wipe that out.
    pub fn settles(&self, at: f64) -> bool {
        self.sent.kick.is_some_and(|(kick, _)| kick.settles(at))
    }

    /// The operator moves the duck, or cuts its power: it is not got up against their will.
    pub fn yield_to_operator(&mut self) {
        self.stop();
        self.leaves_it = true;
    }

    /// Lets go of the duck: it was stopped, or is another one from now on.
    pub fn sleep(&mut self) -> bool {
        let walked = self.stop();
        self.engine.sleep();
        // The lamp and the beak are put right when there is a duck to tell.
        let sent = Sent { beak: self.sent.beak, lamp_was: self.sent.lamp_was, ..Sent::default() };
        *self = Self { engine: self.engine, trackers: self.trackers, ended: self.ended, refused: self.refused, leaves_it: self.leaves_it, has_tof: self.has_tof, idle: self.idle, charges: self.charges, lamp_is_taken: self.lamp_is_taken, dark: self.dark, holds_until: self.holds_until, sent, ..Self::default() };
        walked
    }

    /// Somebody else lights the lamp from now on: how it was before the dance, if that had changed it.
    pub fn give_lamp(&mut self) -> Option<[u8; 3]> {
        self.sent.lamp_was.take()
    }

    /// Another duck from now on, see [`Self::sleep`].
    pub fn change_duck(&mut self) -> bool {
        let walked = self.sleep();
        // One that is found lying may have been relaxed by the operator.
        (self.sent, self.ended, self.leaves_it, self.has_tof) = (Sent::default(), None, true, None);
        walked
    }

    /// A tool moved the head or the body: that is where they rest from now on.
    pub fn heed(&mut self, act: &Act, is_stock_body: bool) {
        if let Act::Send(command) = act {
            match command.unscoped() {
                UiCmd::Head(head) => self.engine.hold_head(head, is_stock_body),
                UiCmd::BodyPose(body) => self.engine.hold_body(body),
                _ => {}
            }
        }
    }

    /// Ends the game if the duck, as it is in this frame, or the operator does not let it go on; also before
    /// anybody is told how the game goes. Returns whether the companion may move the duck now.
    pub fn check(&mut self, now: &Now, acts: &mut Vec<Act>) -> bool {
        let duck = now.duck;
        let is_there = duck.source == DuckSource::Sim || duck.connected;
        if now.stopped || duck.operator_stop != OperatorStop::None || is_stopped(duck) || !is_there {
            if self.engine.is_awake() || self.engine.playing().is_some() || self.is_animated() {
                self.sleep();
            }
            self.pose_notice = duck.notice;
            return false;
        }
        if now.paused {
            return false;
        }
        if now.hands {
            // Whoever walks the duck has replaced this stick already.
            self.stop();
        }
        if duck.session != self.refused.0 {
            self.refused = (duck.session, [false; 4]);
            self.pose_notice = Notice::None;
        }
        if may_pose(duck) {
            if duck.notice != self.pose_notice {
                self.pose_notice = Notice::None;
                if let Notice::Refused(of) = duck.notice {
                    (0..KINDS.len()).filter(|i| KINDS[*i] == of).for_each(|i| self.refused.1[i] = true);
                }
            }
        } else {
            self.pose_notice = duck.notice;
        }
        self.heed_refusals(now);
        if let Some(why) = self.hindrance(now) {
            self.ended = self.engine.stop(why).or(self.ended);
            if self.halts() {
                acts.push(Act::Send(UiCmd::Drive(Stick::now([0.; 3], duck.session))));
            }
        }
        true
    }

    /// One frame: as many steps as are due, then what came of them. Returns what the duck wants to say.
    pub fn tick(&mut self, now: &Now, around: &Around, acts: &mut Vec<Act>) -> Option<Cue> {
        let duck = now.duck;
        let passed = (now.at - self.at.replace(now.at).unwrap_or(now.at)).max(0.);
        // Also while it rests: what was seen before that must not count as new afterwards.
        self.grow_old(passed as f32);
        if duck.tof_status.iter().any(|status| *status != TOF_NO_TARGET) {
            self.has_tof = Some(duck.session);
        }
        self.note_turn(now);
        if let Some(to) = self.toward.take() {
            self.hint = Some(Sighting { at: toward(duck, to), age_s: 0. });
        }
        if let Some(onset) = self.onset.take_if(|onset| f64::from(onset.age_s) >= 2. * VOICE_SETTLES) {
            (self.hint, self.voiced) = (Some(Sighting { age_s: 0., ..onset }), Some(now.at));
        }
        self.leaves_it &= duck.fallen || !duck.mode.is_balancing();
        if around.is_walked {
            // A tool has replaced this stick already.
            self.stop();
        }
        if !self.check(now, acts) {
            return None;
        }
        let robot_looks = self.robot_looks(duck, around, now.at);
        self.robot_had_head |= robot_looks;
        if around.loudness.is_none() {
            self.beat = BeatTracker::default();
        }
        if self.settles(now.at) {
            // It stands still for this. Its poses go on from where they are: a jump could topple it.
            self.owed_s = 0.;
            return None;
        }
        let attends = around.listening || around.thinking || around.speech.is_some() || around.shown;
        let is_animated = self.is_animated();
        // One that is let loose talks to itself.
        self.attends = attends && (!is_animated || around.listening || around.thinking || around.shown);
        self.engine.never_rests = self.idle != Idle::Still || is_animated;
        if is_animated && now.hands {
            self.hold_idle(now.at);
        }
        // A command wipes out what the duck last said on the screen, so for a while there is none.
        if duck.notice != std::mem::replace(&mut self.stale_notice, duck.notice) && duck.notice != Notice::None {
            self.holds_until = self.holds_until.max(now.at + IDLE_WAITS);
        }
        if self.rouse(now, acts) {
            self.owed_s = 0.;
            self.pause(Rest::Rouses);
            return None;
        }
        if self.idles() && (now.hands || now.at < self.holds_until || !duck.mode.has_torque() && !duck.fallen) {
            self.owed_s = 0.;
            self.pause(if now.hands { Rest::Operator } else if now.at < self.holds_until { Rest::Waits } else { Rest::Limp });
            // Whoever drives has replaced this stick already.
            if self.halts() && !now.hands {
                acts.push(Act::Send(UiCmd::Drive(Stick::now([0.; 3], duck.session))));
            }
            return None;
        }
        if attends || self.engine.playing().is_some() || self.engine.never_rests {
            self.engine.wake(head_of(duck), duck.is_stock_body);
        }
        if !self.engine.is_awake() {
            self.owed_s = 0.;
            acts.extend(self.sent.lamp_was.take().map(|lamp| Act::Send(UiCmd::Flashlight(lamp))));
            return None;
        }
        // After a pause the duck goes on from there and does not hurry after it.
        self.owed_s = if passed > 0.25 { 0. } else { self.owed_s + passed };
        let steps = (self.owed_s / f64::from(STEP_S)) as u32;
        if steps == 0 {
            return None;
        }
        self.owed_s -= f64::from(steps) * f64::from(STEP_S);
        let poses = may_pose(duck) && !around.settles;
        if self.robot_had_head {
            // Its next pose, whenever that may go out, begins where the robot has left the head.
            let head = head_of(duck);
            self.engine.resume_head(head, duck.is_stock_body);
            self.sent.head = Some(head);
            self.robot_had_head = robot_looks || !poses;
        }
        self.look_around(duck);
        let mut inputs = self.inputs(duck, around);
        let (mut cue, mut skill) = (None, None);
        let mut out = None;
        for _ in 0..steps {
            if let Some(level) = around.loudness {
                self.beat.hear(level, STEP_S);
            }
            inputs.beat = self.beat.beat();
            let step = self.engine.step(STEP_S, &inputs);
            (cue, skill) = (cue.or(step.cue), skill.or(step.skill));
            self.ended = step.ended.or(self.ended);
            out = Some(step);
        }
        let out = out.filter(|out| out.moves)?;

        let session = duck.session;
        let mut send = |motion| acts.push(Act::Send(UiCmd::Scoped(session, motion)));
        let Sent { head, body, beak, drive, walk, kick, drive_due, lamp_due, lamp_was } = &mut self.sent;
        let asked = Asked { at: now.at, stale: duck.notice };
        let [no_head, no_body, no_beak, no_lamp] = self.refused.1;
        // It would refuse them, and say so on the screen.
        let (no_body, no_beak) = (no_body || duck.is_bridge, no_beak || duck.is_bridge);
        let differs = |a: &[f32], b: Option<&[f32]>, least: f32| b.is_none_or(|b| a.iter().zip(b).any(|(a, b)| (a - b).abs() > least));
        if poses {
            if !robot_looks && !no_head && differs(&out.head, head.as_ref().map(|v| &v[..]), HEAD_LEAST) {
                *head = Some(out.head);
                send(Motion::Head(out.head));
            }
            if !robot_looks && !no_body && !inputs.docked && differs(&out.body, body.as_ref().map(|v| &v[..]), BODY_LEAST) {
                *body = Some(out.body);
                send(Motion::BodyPose(out.body));
            }
            // While it speaks, the beak follows the sound itself.
            let open = if around.speech.is_some() || out.beak < BEAK_LEAST { 0. } else { out.beak };
            if !no_beak && around.speech.is_none() && ((open - *beak).abs() > BEAK_LEAST || open == 0. && *beak != 0.) {
                *beak = open;
                send(Motion::Beak(open));
            }
            if let Some(skill) = skill {
                *kick = Some((asked, skill));
                send(Motion::Skill(skill));
            }
        } else if let Some(skill) = skill.filter(|skill| *skill == SkillRequest::StandUp && !around.settles) {
            // It lies without torque, and getting up takes it back.
            self.rouse = Rouse::Done;
            send(Motion::Skill(skill));
        }
        if out.walk != [0.; 3] {
            // What it must not go on towards does not wait for its turn, also while it still turns.
            let halts = drive[0] != 0. && out.walk[0] * drive[0] <= 0.;
            if halts || now.at >= *drive_due {
                walk.get_or_insert(asked);
                (*drive, *drive_due) = (out.walk, now.at + DRIVE_EVERY);
                acts.push(Act::Send(UiCmd::Drive(Stick::now(out.walk, session))));
            }
        } else if std::mem::take(drive) != [0.; 3] {
            *drive_due = 0.;
            acts.push(Act::Send(UiCmd::Drive(Stick::now([0.; 3], session))));
        }
        if let Some(lamp) = out.lamp.filter(|_| !no_lamp && !self.lamp_is_taken) {
            lamp_was.get_or_insert(duck.flashlight_rgb);
            if now.at >= *lamp_due {
                *lamp_due = now.at + LAMP_EVERY;
                acts.push(Act::Send(UiCmd::Flashlight(lamp)));
            }
        } else if let Some(lamp) = lamp_was.take() {
            acts.push(Act::Send(UiCmd::Flashlight(lamp)));
        }
        cue
    }

    fn pause(&mut self, rest: Rest) {
        if self.engine.plays_alone() {
            self.engine.stop(Outcome::Stopped);
        }
        self.engine.animated_mut().into_iter().for_each(|animate| animate.pause(Some(rest)));
    }

    /// What the duck refuses while it lives by itself it is not asked for again.
    fn heed_refusals(&mut self, now: &Now) {
        if self.engine.playing().is_some() && !self.engine.plays_alone() || !self.is_animated() {
            return;
        }
        let notice = now.duck.notice;
        let walk = self.sent.walk.as_mut().is_some_and(|walk| walk.is_refused(now.at, notice, notice == Notice::Refused(kind::DRIVE)));
        let skill = self.refused_skill(now);
        let Some(animate) = self.engine.animated_mut() else { return };
        if walk {
            animate.refuse_walk();
        }
        // One that it was only too busy for, or not ready for, it may be asked for later.
        if let Some(skill) = skill.filter(|_| matches!(notice, Notice::Refused(_) | Notice::NeedsPolicy(_))) {
            animate.refuse(skill);
        }
    }

    /// The skill that was just asked for, if the duck has refused it.
    fn refused_skill(&mut self, now: &Now) -> Option<SkillRequest> {
        let notice = now.duck.notice;
        // Nobody objected in time: what the duck refuses from now on is something else.
        self.sent.kick.take_if(|(kick, _)| !kick.settles(now.at));
        let (kick, skill) = self.sent.kick.as_mut()?;
        let says_no = matches!(notice, Notice::Refused(kind::SKILL) | Notice::MustStand | Notice::Busy(_)) || notice == Notice::NeedsPolicy(*skill);
        kick.is_refused(now.at, notice, says_no).then_some(*skill)
    }

    /// Why the game cannot go on, apart from what the engine senses by itself.
    fn hindrance(&mut self, now: &Now) -> Option<Outcome> {
        let duck = now.duck;
        // A dance is possible with the head alone.
        if self.engine.playing()? != Play::Dance && self.is_docked() {
            return Some(Outcome::Docked);
        }
        if !duck.mode.has_torque() && !duck.picked_up && !duck.fallen {
            let falls = duck.stop == Some(StopCause::Fell) || duck.recovery == FallRecoveryBadge::Falling;
            return Some(if falls { Outcome::Fell } else { Outcome::Stopped });
        }
        // Every game needs the head: it dances with it, and sees the floor and its target with it.
        let [no_head, ..] = self.refused.1;
        let no_walk = duck.notice == Notice::Refused(kind::DRIVE);
        let no_walk = self.sent.walk.as_mut().is_some_and(|walk| walk.is_refused(now.at, duck.notice, no_walk));
        let no_kick = self.refused_skill(now).is_some();
        (no_head || no_walk || no_kick).then_some(Outcome::Refused)
    }

    fn grow_old(&mut self, seconds: f32) {
        for seen in [&mut self.person, &mut self.ball, &mut self.hint, &mut self.onset] {
            if let Some(sighting) = seen {
                sighting.age_s += seconds;
            }
            seen.take_if(|sighting| !(sighting.age_s < FORGET_S));
        }
    }

    /// Where the ball is, in the simulator.
    fn look_around(&mut self, duck: &DuckSnapshot) {
        if duck.source == DuckSource::Sim {
            let head = &duck.link_poses[HEAD_LINK];
            let eye = place(head, sensor_m(duck.is_stock_body));
            let [w, x, y, z] = head.quat;
            let to = turn([w, -x, -y, -z], [0, 1, 2].map(|i| f64::from(duck.ball[i]) - eye[i]));
            let (side, up) = (to[1].atan2(to[0]), to[2].atan2(to[0]));
            if to[0] > 0. && side.abs() < CAMERA_RAD[0] && up.abs() < CAMERA_RAD[1] && to[0] < CAMERA_M {
                self.ball = Some(Sighting { at: duck.ball, age_s: 0. });
            }
        }
    }

    fn inputs(&self, duck: &DuckSnapshot, around: &Around) -> CompanionInputs {
        let torso = &duck.link_poses[0];
        let quat = torso.quat.map(|v| v as f32);
        let [_, _, heading] = roll_pitch_yaw(quat);
        let place = [torso.pos[0] as f32, torso.pos[1] as f32];
        let is_animated = self.is_animated() && self.engine.playing().is_none_or(|_| self.engine.plays_alone());
        let ball = self.ball.filter(|_| self.engine.playing() == Some(Play::KickBall)).map(|ball| [ball.at[0], ball.at[1]]);
        CompanionInputs {
            e_stop: false,
            in_hand: duck.picked_up,
            fallen: duck.fallen,
            rising: duck.recovery.is_getting_up(),
            can_rise: fell_in_sim(duck) && !self.leaves_it && duck.recovery != FallRecoveryBadge::Parked && duck.recovery != FallRecoveryBadge::Falling,
            balancing: duck.mode.is_balancing(),
            is_busy: runs_skill(duck),
            is_walking: duck.mode == DuckMode::Walk,
            lean_rad: tilt(quat),
            place,
            heading,
            torso: quat,
            head_at: duck.link_poses[HEAD_LINK].pos.map(|v| v as f32),
            feet: feet(duck, place, heading),
            is_stock_body: duck.is_stock_body,
            gait: if is_animated { stroll(duck) } else { gait(duck) },
            person: self.person,
            ball: self.ball,
            ground: if self.has_tof == Some(duck.session) { ground(duck, place, heading, ball) } else { Ground::default() },
            listening: around.listening,
            thinking: around.thinking,
            ponders: around.ponders,
            hint: self.hint,
            docked: self.is_docked(),
            dark: self.dark,
            speech: around.speech,
            shown: around.shown,
            beat: None,
            alone: Alone {
                roams: self.may_roam() && !duck.is_bridge,
                // A robot that lost its torque while it lay was relaxed by somebody, unless it lay so when it was let loose.
                may_rise: fell_in_sim(duck) && !self.leaves_it || self.rouse == Rouse::Due || duck.source == DuckSource::LiveLink && duck.mode.has_torque() && !self.leaves_it,
                is_taken: around.is_walked,
                has_tof: self.has_tof == Some(duck.session),
                sits: sits(duck),
                // The simulated duck has a supply of 5 V and no pack.
                pack_v: if duck.source == DuckSource::LiveLink { duck.battery_v } else { 0. },
                pack_pct: duck.telemetry.battery_pct,
                motor_c: duck.servo_health.iter().map(|servo| servo.temp_c).fold(duck.telemetry.motor_max_c, f32::max),
                frontier: self.frontier,
                thing: self.thing,
            },
        }
    }
}

/// Whether one of the duck's trained movements is under way. A robot tells it by the policy that drives it.
fn runs_skill(duck: &DuckSnapshot) -> bool {
    let mode = duck.telemetry.policy_mode.as_str();
    let skills = [PolicySlot::SitStand, PolicySlot::GroundPick, PolicySlot::KickLeft, PolicySlot::KickRight, PolicySlot::Roulade];
    duck.skill.is_some() || skills.iter().any(|slot| slot.name() == mode)
}

fn sits(duck: &DuckSnapshot) -> bool {
    duck.skill == Some(SkillRequest::SitToggle) || duck.telemetry.policy_mode.as_str() == PolicySlot::SitStand.name()
}

/// The one stop that the duck may be got up from by itself. A robot has its own guard for that: asked to
/// from here, one that somebody made limp would take its torque back.
fn fell_in_sim(duck: &DuckSnapshot) -> bool {
    duck.source == DuckSource::Sim && duck.stop == Some(StopCause::Fell)
}

/// The duck itself says that it is stopped, whoever did it.
fn is_stopped(duck: &DuckSnapshot) -> bool {
    !fell_in_sim(duck) && (duck.mode == DuckMode::EmergencyStop || duck.stop.is_some())
}

/// A place that far to the left of and above where the head looks, one metre away.
fn toward(duck: &DuckSnapshot, [left, up]: [f32; 2]) -> [f32; 3] {
    let head = &duck.link_poses[HEAD_LINK];
    // Along the way the depth sensor's middle looks, on the floor: a head that nods hears no better.
    let [x, y, _] = turn(head.quat, [1., 0., 0.]);
    let heading = (y as f32).atan2(x as f32) + left;
    [head.pos[0] as f32 + heading.cos() * up.cos(), head.pos[1] as f32 + heading.sin() * up.cos(), head.pos[2] as f32 + up.sin()]
}

/// The speeds that carry this duck. The simulator's trained policies stand still when asked for less than
/// about 0.25 m/s, and turn on the spot from 1.2 rad/s on; the built-in gait has less to give.
fn gait(duck: &DuckSnapshot) -> Gait {
    match duck.source {
        DuckSource::LiveLink => Gait { cruise: LIVE_WALK_MOST[0], slow: 0.08, turn: LIVE_WALK_MOST[2] },
        DuckSource::Sim if duck.policy.loaded > 0 => Gait { cruise: 0.32, slow: 0.27, turn: 1.2 },
        DuckSource::Sim => Gait { cruise: 0.1, slow: 0.06, turn: 0.6 },
    }
}

/// The same for a duck that is let loose. A robot walks by the same policy as the simulated one, so it is asked for what
/// makes that walk, a few steps at a time.
fn stroll(duck: &DuckSnapshot) -> Gait {
    if duck.source == DuckSource::Sim && duck.policy.loaded == 0 { gait(duck) } else { STROLL }
}

/// How the head is posed now, off its rest, as its joints have it.
fn head_of(duck: &DuckSnapshot) -> Head {
    let rest = if duck.is_stock_body { JointAxisMap::real_hardware().standing_pose() } else { DEFAULT_POSE };
    std::array::from_fn(|i| {
        let joint = Joint::NeckPitch as usize + i;
        let servo = &duck.servo_health[joint];
        if servo.online { servo.angle_rad - rest[joint] } else { 0. }
    })
}

/// A place in the room as the body sees it: forward and to the left.
fn seen_from(place: [f32; 2], heading: f32, at: [f64; 3]) -> [f32; 2] {
    let ((sin, cos), x, y) = (heading.sin_cos(), at[0] as f32 - place[0], at[1] as f32 - place[1]);
    [x * cos + y * sin, y * cos - x * sin]
}

/// See [`CompanionInputs::feet`].
fn feet(duck: &DuckSnapshot, place: [f32; 2], heading: f32) -> [[f32; 2]; 2] {
    [0, 4].map(|first| {
        let corners = duck.foot_contacts[first..first + 4].iter().map(|corner| seen_from(place, heading, corner.point));
        corners.fold([f32::NEG_INFINITY, 0.], |[toe, middle], [x, y]| [toe.max(x), middle + y / 4.])
    })
}

/// What the depth sensor's zones say of the way ahead, on a duck that has one: seeing nothing where the
/// floor should be is an edge. `but` is a ball that is meant to be walked up to.
pub fn ground(duck: &DuckSnapshot, at: [f32; 2], heading: f32, but: Option<[f32; 2]>) -> Ground {
    let head = &duck.link_poses[HEAD_LINK];
    let eye = place(head, sensor_m(duck.is_stock_body));
    let mut out = Ground::default();
    let mut gone = 0;
    for zone in 0..duck.tof_status.len() {
        let ray = turn(head.quat, direction(zone));
        let far = f64::from(duck.tof_dist_mm[zone]) * 1e-3;
        let along = |far: f64| [0, 1, 2].map(|i| eye[i] + ray[i] * far);
        // Where the ray would meet the floor: something has to be there.
        let floor = (ray[2] < -0.05).then(|| -eye[2] / ray[2]).filter(|far| *far < 1.2).map(|far| seen_from(at, heading, along(far)));
        let is_seen = tof_is_usable(duck.tof_status[zone]) && far > 0.03;
        let point = along(far);
        if let Some([x, y]) = floor.filter(|_| !is_seen || point[2] < -0.05) {
            gone += u32::from((0. ..0.45).contains(&x) && y.abs() < 0.14);
        }
        if !is_seen {
            continue;
        }
        let [x, y] = seen_from(at, heading, point);
        if point[2].abs() < 0.025 {
            out.floor |= (0.04..0.75).contains(&x) && y.abs() < 0.12;
        } else if (0.025..0.35).contains(&point[2]) && x > 0.04 {
            if point[2] < BALL_TOP_M && but.is_some_and(|but| (point[0] as f32 - but[0]).hypot(point[1] as f32 - but[1]) < 3. * BALL_RADIUS_M) {
                continue;
            }
            if y.abs() < 0.11 {
                out.ahead_m = out.ahead_m.min(x);
            }
            if x < 0.6 {
                (out.left_m, out.right_m) = (out.left_m.max(y), out.right_m.max(-y));
            }
        }
    }
    // One zone alone may just have missed.
    out.edge = gone >= 2;
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::link::FaceReflexState;

    #[test]
    fn it_looks_after_whoever_talks_and_never_shakes_its_head_at_them() {
        let mut companion = Companion::default();
        let mut hear_turned = |at: f64, left: f32, is_onset: bool, [head, body]: [f32; 2]| {
            let mut duck = DuckSnapshot::new(DuckSource::LiveLink);
            (duck.servo_health[Joint::HeadYaw as usize].vel_rad_s, duck.body_imu.gyro_rad_s[2]) = (head, body);
            companion.hear_voice(Direction { left, is_onset }, &Now { at, duck: &duck, stopped: false, paused: false, hands: false, sees: true, mute: None, docked: true });
            companion.toward.take().map(|[left, _]| left)
        };
        // Its legs turn it for as long as they like, and its neck never goes unnoticed.
        assert_eq!(hear_turned(-9., 0.5, true, [0., 0.]), Some(0.5));
        assert_eq!((hear_turned(-8.5, 0.6, false, [0., 1.]), hear_turned(-8.1, 0.6, false, [0., 1.])), (None, Some(0.6)));
        for at in [-7.6, -7., -6., -4.] {
            assert_eq!(hear_turned(at, 0.6, false, [-1., 1.]), None, "the two do not cancel out, {at}");
        }
        assert_eq!((hear_turned(-3.95, 0.6, false, [0.; 2]), hear_turned(-3.8, 0.6, false, [0.; 2])), (None, Some(0.6)), "what it hears is older than its pose");
        let mut hear = |at: f64, left: f32, is_onset: bool, turns: f32| hear_turned(at, left, is_onset, [turns, 0.]);
        assert_eq!(hear(0., 0.8, true, 0.), Some(0.8), "at once");
        // While the head goes there the voice seems to be elsewhere.
        for (at, left) in [(0.1, 0.4), (0.2, -0.3), (0.39, -0.5)] {
            assert_eq!(hear(at, left, false, 2.), None, "{at}");
        }
        assert_eq!(hear(0.5, -0.3, false, 2.), None, "it still turns");
        assert_eq!((hear(0.5, 0.05, false, 0.), hear(0.6, -0.08, false, 0.)), (None, None), "right before it");
        // Somebody else goes on, without a pause.
        assert_eq!(hear(0.7, -0.9, false, 0.), Some(-0.9));
        assert_eq!(hear(9., f32::NAN, true, 0.), None);
        // However long they talk, each second at most two or three turns.
        let turns = (0..1000).filter(|i| hear(10. + f64::from(*i) * 0.03, if i % 2 == 0 { 0.5 } else { -0.5 }, false, 0.).is_some()).count();
        assert!((60..=76).contains(&turns), "{turns} in 30 s");
    }

    #[test]
    fn a_bridge_is_asked_for_nothing_that_it_would_refuse() {
        for is_bridge in [false, true] {
            let mut companion = Companion { idle: Idle::Full, ..Companion::default() };
            let mut duck = DuckSnapshot::new(DuckSource::LiveLink);
            (duck.connected, duck.mode, duck.is_bridge) = (true, DuckMode::Stand, is_bridge);
            companion.begin(Play::Dance);
            let (mut acts, mut asked) = (Vec::new(), [false; 2]);
            for frame in 0..600 {
                let now = Now { at: f64::from(frame) / 60., duck: &duck, stopped: false, paused: false, hands: false, sees: true, mute: None, docked: false };
                companion.check(&now, &mut acts);
                companion.tick(&now, &Around::default(), &mut acts);
            }
            for act in acts {
                let Act::Send(UiCmd::Scoped(_, motion)) = act else { continue };
                asked[0] |= matches!(motion, Motion::Head(_));
                asked[1] |= matches!(motion, Motion::BodyPose(_) | Motion::Beak(_));
            }
            assert_eq!(asked, [true, !is_bridge]);
        }
    }

    /// The head and body poses that a connected robot is sent in so many frames.
    fn poses(companion: &mut Companion, duck: &DuckSnapshot, around: &Around, frame: &mut u32, frames: u32) -> Vec<Motion> {
        let mut acts = Vec::new();
        for _ in 0..frames {
            *frame += 1;
            let now = Now { at: f64::from(*frame) / 60., duck, stopped: false, paused: false, hands: false, sees: true, mute: None, docked: false };
            companion.check(&now, &mut acts);
            companion.tick(&now, around, &mut acts);
        }
        let pose = |act| match act {
            Act::Send(UiCmd::Scoped(_, motion @ (Motion::Head(_) | Motion::BodyPose(_)))) => Some(motion),
            _ => None,
        };
        acts.into_iter().filter_map(pose).collect()
    }

    fn standing_robot() -> DuckSnapshot {
        let mut duck = DuckSnapshot::new(DuckSource::LiveLink);
        (duck.connected, duck.mode) = (true, DuckMode::Stand);
        (duck.link_poses[0].quat, duck.link_poses[HEAD_LINK].quat) = ([1., 0., 0., 0.], [1., 0., 0., 0.]);
        duck
    }

    #[test]
    fn while_the_robot_looks_for_whoever_called_it_is_not_posed() {
        let mut companion = Companion { idle: Idle::Full, ..Companion::default() };
        let (mut duck, mut frame) = (standing_robot(), 0);
        companion.begin(Play::Dance);
        let mut is_posed = |companion: &mut Companion, duck: &DuckSnapshot, frames: u32| !poses(companion, duck, &Around::default(), &mut frame, frames).is_empty();
        assert!(is_posed(&mut companion, &duck, 120));
        // Before the robot has told of it, and then for as long as it does.
        companion.yield_to_robot(2.);
        assert!(!is_posed(&mut companion, &duck, 28));
        // The dance has the head back after the search, whoever talks.
        for (phase, yields) in [(ReflexPhase::WakeVerify, true), (ReflexPhase::Scanning, true), (ReflexPhase::Tracking, false), (ReflexPhase::Scanning, true), (ReflexPhase::Idle, false)] {
            duck.face_reflex = Some(FaceReflexState { phase, lip_talking: true, ..Default::default() });
            assert_eq!(is_posed(&mut companion, &duck, 60), !yields, "{phase:?}");
        }
        // One that does not look for anybody never says so.
        duck.face_reflex = None;
        companion.yield_to_robot(f64::from(120 + 28 + 300) / 60.);
        assert!(!is_posed(&mut companion, &duck, 28) && is_posed(&mut companion, &duck, 60));
    }

    #[test]
    fn a_robot_that_looks_at_whoever_it_talks_with_goes_on_doing_so() {
        let quiet = Around::default();
        let talks = [Around { listening: true, ..quiet }, Around { thinking: true, ..quiet }, Around { speech: Some(0.5), ..quiet }];
        for (lip_talking, around) in [(true, quiet), (false, talks[0]), (false, talks[1]), (false, talks[2])] {
            let mut companion = Companion { idle: Idle::Full, ..Companion::default() };
            let (mut duck, mut frame) = (standing_robot(), 0);
            assert!(!poses(&mut companion, &duck, &around, &mut frame, 60).is_empty());
            let sees = |phase, lip_talking| Some(FaceReflexState { phase, lip_talking, ..Default::default() });
            duck.face_reflex = sees(ReflexPhase::Scanning, false);
            assert_eq!(poses(&mut companion, &duck, &around, &mut frame, 60), []);
            // It has found them, and they talk with pauses.
            for _ in 0..4 {
                duck.face_reflex = sees(ReflexPhase::Tracking, lip_talking);
                assert_eq!(poses(&mut companion, &duck, &around, &mut frame, 60), [], "{lip_talking} {around:?}");
                duck.face_reflex = sees(ReflexPhase::Tracking, false);
                assert_eq!(poses(&mut companion, &duck, &quiet, &mut frame, 20), []);
            }
            assert!(!poses(&mut companion, &duck, &quiet, &mut frame, 120).is_empty(), "the talk is over");
        }
    }

    #[test]
    fn the_head_goes_on_from_where_the_robot_has_left_it() {
        const YAW: usize = Joint::HeadYaw as usize;
        for (is_stock_body, settles) in [(false, false), (true, false), (true, true)] {
            let mut companion = Companion { idle: Idle::Full, ..Companion::default() };
            let (mut duck, mut frame, quiet) = (standing_robot(), 0, Around::default());
            duck.is_stock_body = is_stock_body;
            let rest = if is_stock_body { JointAxisMap::real_hardware().standing_pose() } else { DEFAULT_POSE };
            for (servo, rest) in duck.servo_health.iter_mut().zip(rest) {
                (servo.online, servo.angle_rad) = (true, rest);
            }
            // Somebody was heard to its right, and whoever calls is to its left.
            let heard = Some(Sighting { at: toward(&duck, [-0.7, 0.]), age_s: 0. });
            companion.hint = heard;
            let yaws = |poses: Vec<Motion>| poses.into_iter().filter_map(|pose| if let Motion::Head(head) = pose { Some(head[2]) } else { None }).collect::<Vec<_>>();
            assert!(yaws(poses(&mut companion, &duck, &quiet, &mut frame, 90)).last().is_some_and(|yaw| *yaw < -0.5));
            duck.face_reflex = Some(FaceReflexState { phase: ReflexPhase::Scanning, ..Default::default() });
            assert_eq!(poses(&mut companion, &duck, &quiet, &mut frame, 60), []);
            // The robot turns until the last moment.
            duck.servo_health[YAW].angle_rad = rest[YAW] + 0.6;
            duck.face_reflex = None;
            companion.robot_looks_until = 0.;
            companion.hint = heard;
            // A command that the duck may object to delays the next pose, and it begins there all the same.
            assert!(!settles || poses(&mut companion, &duck, &Around { settles, ..quiet }, &mut frame, 30).is_empty());
            let back = yaws(poses(&mut companion, &duck, &quiet, &mut frame, 120));
            assert!((back[0] - 0.6).abs() < 0.05, "begins at {}", back[0]);
            assert!(back.windows(2).all(|pair| (pair[0] - pair[1]).abs() < 0.15) && back.last().is_some_and(|yaw| *yaw < -0.5), "{back:?}");
        }
    }

    /// Somebody in view says nothing. Another one begins to talk while the neck turns, and is heard once more when it
    /// rests, or never again.
    #[test]
    fn whoever_begins_to_talk_while_the_head_turns_is_looked_at_and_not_who_is_in_view() {
        const FRAME: f64 = 1. / 60.;
        for (goes_on, rests, old_hint) in [(true, true, false), (true, true, true), (false, true, false), (false, false, false)] {
            let mut companion = Companion { trackers: Trackers { person: true, ball: false }, ..Companion::default() };
            let mut duck = DuckSnapshot::new(DuckSource::LiveLink);
            duck.link_poses[0].quat = [1., 0., 0., 0.];
            duck.link_poses[HEAD_LINK].quat = [1., 0., 0., 0.];
            let silent = toward(&duck, [-0.8, 0.3]);
            if old_hint {
                companion.hint = Some(Sighting { at: silent, age_s: 1. });
            }
            let mut waited = false;
            for frame in 0..90 {
                let turns = !rests || frame < 12;
                duck.servo_health[Joint::HeadYaw as usize].vel_rad_s = if turns { 1. } else { 0. };
                let now = Now { at: f64::from(frame) * FRAME, duck: &duck, stopped: false, paused: false, hands: false, sees: true, mute: None, docked: true };
                companion.person = Some(Sighting { at: silent, age_s: 0. });
                if frame == 3 {
                    companion.hear_voice(Direction { left: 0.6, is_onset: true }, &now);
                    assert!(companion.toward.is_none() && companion.onset.is_some(), "not while it turns");
                }
                if goes_on && frame > 3 && frame % 4 == 0 {
                    // The head has come to rest right before them.
                    companion.hear_voice(Direction { left: 0.02, is_onset: false }, &now);
                }
                waited |= companion.onset.is_some();
                companion.tick(&now, &Around::default(), &mut Vec::new());
            }
            assert!(waited && companion.onset.is_none(), "it waits, and not forever");
            let inputs = companion.inputs(&duck, &Around::default());
            let looks = companion.engine.worth_a_look(&inputs, false, 0.).unwrap();
            let want = toward(&duck, [if goes_on { 0.02 } else { 0.6 }, 0.3]);
            assert!((0..3).all(|i| (looks[i] - want[i]).abs() < 1e-3), "{looks:?} {want:?}, not {silent:?}");
        }
    }

    /// The whole loop: the head turns to where a voice seems to be, and what its microphones hear of that comes late.
    #[test]
    fn a_voice_that_comes_late_makes_its_head_turn_once_and_never_back() {
        const FRAME: f64 = 1. / 60.;
        for (late, voice, fastest) in [(3, 0.8f32, 3f32), (5, 0.8, 3.), (5, -0.6, 3.), (6, 0.8, 3.), (5, 0.8, 0.4), (6, -0.8, 0.25)] {
            let mut companion = Companion::default();
            let mut duck = DuckSnapshot::new(DuckSource::LiveLink);
            let (mut yaw, mut target, mut turns) = (0f32, 0f32, 0);
            let mut was = std::collections::VecDeque::from(vec![0f32; late]);
            // They talk on for ten seconds.
            for frame in 0..600 {
                let now = Now { at: f64::from(frame) * FRAME, duck: &duck, stopped: false, paused: false, hands: false, sees: true, mute: None, docked: true };
                companion.note_turn(&now);
                let heard_at = was.pop_front().unwrap();
                // Every 60 ms or so they are placed, never quite the same.
                if frame % 4 == 0 {
                    let blur = if frame % 8 == 0 { 0.03 } else { -0.03 };
                    companion.hear_voice(Direction { left: voice - heard_at + blur, is_onset: frame == 0 }, &now);
                }
                if let Some([left, _]) = companion.toward.take() {
                    (target, turns) = (yaw + left, turns + 1);
                }
                let speed = (9. * (target - yaw)).clamp(-fastest, fastest);
                assert!(speed * voice.signum() > -1e-3, "{late} frames late, at {fastest} rad/s: back at {:.2} s", now.at);
                yaw += speed * FRAME as f32;
                duck.servo_health[Joint::HeadYaw as usize].vel_rad_s = speed;
                was.push_back(yaw);
            }
            assert!(turns == 1 && (yaw - voice).abs() < 0.05, "{late} frames late, at {fastest} rad/s: {turns} turns, to {yaw}");
        }
    }
}
