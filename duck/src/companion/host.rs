//! Between the companion and the duck: what the duck's state means to it, and its wishes as commands.
//! It runs on the app's frames and makes steps of a fixed length out of them.
use super::gaze::Head;
use super::play_modes::{BeatTracker, Play, BALL_RADIUS_M};
use super::{CompanionEngine, CompanionInputs, Cue, Gait, Ground, Outcome, Sighting, STEP_S};
use crate::ai::tools::{Act, Now, LIVE_WALK_MOST};
use crate::daemon::tof::{direction, place, turn, HEAD_LINK, SENSOR_M};
use crate::link::kind;
use crate::types::{tof_is_usable, DuckSnapshot, DuckSource, FallRecoveryBadge, Motion, Notice, OperatorStop, Stick, UiCmd};
use fab_microduck::behavior::StopCause;
use fab_microduck::cad::{Joint, DEFAULT_POSE};
use fab_microduck::imu::{roll_pitch_yaw, tilt};
use fab_microduck::policy_set::JointAxisMap;

/// How often a walk is told again, s: well inside the duck's own deadman.
const DRIVE_EVERY: f64 = 0.05;
/// How often the lamp may change, s.
const LAMP_EVERY: f64 = 0.08;
/// A change smaller than this is not worth a command, rad, m and share.
const HEAD_LEAST: f32 = 0.003;
const BODY_LEAST: f32 = 0.0004;
const BEAK_LEAST: f32 = 0.03;
/// Half of what the head's camera sees to the side, and up and down, rad.
const CAMERA_RAD: [f64; 2] = [0.55, 0.45];
const CAMERA_M: f64 = 2.5;

/// What there is to find people and the ball with. In the simulator the ball's place is known, and
/// counts while the camera has it in view.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Trackers {
    pub person: bool,
    pub ball: bool,
}

/// What goes on around the duck that its state does not tell.
#[derive(Clone, Copy, Debug, Default)]
pub struct Around {
    pub listening: bool,
    pub thinking: bool,
    pub speech: Option<f32>,
    pub shown: bool,
    /// How loud the microphone hears it, while it is open.
    pub loudness: Option<f32>,
    /// A tool of the model walks the duck.
    pub is_walked: bool,
    /// The duck may still object to another command, which one more would wipe out.
    pub settles: bool,
}

/// What was sent last.
#[derive(Default)]
struct Sent {
    head: Option<Head>,
    body: Option<[f32; 3]>,
    beak: f32,
    drives: bool,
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
    /// How the last game ended, until it was told.
    pub ended: Option<(Play, Outcome)>,
    beat: BeatTracker,
    at: Option<f64>,
    owed_s: f64,
    sent: Sent,
    /// What this robot said that it cannot do, in that session.
    refused: (u32, [bool; 4]),
}

/// The kinds of command whose refusal ends their use.
const KINDS: [u8; 4] = [kind::HEAD, kind::BODY_POSE, kind::BEAK, kind::FLASHLIGHT];

impl Companion {
    pub fn begin(&mut self, play: Play) {
        self.ended = None;
        self.engine.play(play);
    }

    /// Ends the game. Returns whether the duck was walking for it: it must be told to stand.
    pub fn stop(&mut self) -> bool {
        self.ended = self.engine.stop(Outcome::Stopped).or(self.ended);
        std::mem::take(&mut self.sent.drives)
    }

    /// Lets go of the duck: it was stopped, or is another one from now on.
    pub fn sleep(&mut self) -> bool {
        let walked = self.stop();
        self.engine.sleep();
        // The lamp and the beak are put right when there is a duck to tell.
        let sent = Sent { beak: self.sent.beak, lamp_was: self.sent.lamp_was, ..Sent::default() };
        *self = Self { engine: self.engine, trackers: self.trackers, ended: self.ended, refused: self.refused, sent, ..Self::default() };
        walked
    }

    /// Another duck from now on, see [`Self::sleep`].
    pub fn change_duck(&mut self) -> bool {
        let walked = self.sleep();
        (self.sent, self.ended) = (Sent::default(), None);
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

    /// One frame: as many steps as are due, then what came of them. Returns what the duck wants to say.
    pub fn tick(&mut self, now: &Now, around: &Around, acts: &mut Vec<Act>) -> Option<Cue> {
        let duck = now.duck;
        let passed = now.at - self.at.replace(now.at).unwrap_or(now.at);
        let is_there = duck.source == DuckSource::Sim || duck.connected;
        if now.stopped || duck.operator_stop != OperatorStop::None || !is_there {
            if self.engine.is_awake() || self.engine.playing().is_some() {
                self.sleep();
            }
            return None;
        }
        if now.paused {
            return None;
        }
        if now.hands || around.is_walked {
            // Whoever walks the duck has replaced this stick already.
            self.stop();
        }
        if around.loudness.is_none() {
            self.beat = BeatTracker::default();
        }
        let attends = around.listening || around.thinking || around.speech.is_some() || around.shown;
        if attends || self.engine.playing().is_some() || self.engine.never_rests {
            self.engine.wake(head_of(duck), duck.is_stock_body);
        }
        if !self.engine.is_awake() {
            self.owed_s = 0.;
            acts.extend(self.sent.lamp_was.take().map(|lamp| Act::Send(UiCmd::Flashlight(lamp))));
            return None;
        }
        // After a pause the duck goes on from there and does not hurry after it.
        self.owed_s = if passed > 0.25 { 0. } else { self.owed_s + passed.max(0.) };
        let steps = (self.owed_s / f64::from(STEP_S)) as u32;
        if steps == 0 {
            return None;
        }
        self.owed_s -= f64::from(steps) * f64::from(STEP_S);
        self.look_around(duck, steps as f32 * STEP_S);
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
        let Sent { head, body, beak, drives, drive_due, lamp_due, lamp_was } = &mut self.sent;
        if session != self.refused.0 {
            self.refused = (session, [false; 4]);
        }
        if let Notice::Refused(of) = duck.notice {
            (0..KINDS.len()).filter(|i| KINDS[*i] == of).for_each(|i| self.refused.1[i] = true);
        }
        let [no_head, no_body, no_beak, no_lamp] = self.refused.1;
        let differs = |a: &[f32], b: Option<&[f32]>, least: f32| b.is_none_or(|b| a.iter().zip(b).any(|(a, b)| (a - b).abs() > least));
        if duck.mode.has_torque() && !around.settles {
            if !no_head && differs(&out.head, head.as_ref().map(|v| &v[..]), HEAD_LEAST) {
                *head = Some(out.head);
                send(Motion::Head(out.head));
            }
            if !no_body && differs(&out.body, body.as_ref().map(|v| &v[..]), BODY_LEAST) {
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
                send(Motion::Skill(skill));
            }
        } else if let Some(skill) = skill.filter(|_| !around.settles) {
            // It lies without torque, and getting up takes it back.
            send(Motion::Skill(skill));
        }
        if out.walk != [0.; 3] {
            if now.at >= *drive_due {
                (*drives, *drive_due) = (true, now.at + DRIVE_EVERY);
                acts.push(Act::Send(UiCmd::Drive(Stick::now(out.walk, session))));
            }
        } else if std::mem::take(drives) {
            *drive_due = 0.;
            acts.push(Act::Send(UiCmd::Drive(Stick::now([0.; 3], session))));
        }
        if let Some(lamp) = out.lamp.filter(|_| !no_lamp) {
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

    /// Where the ball is, in the simulator. What was seen before gets older.
    fn look_around(&mut self, duck: &DuckSnapshot, seconds: f32) {
        for sighting in [&mut self.person, &mut self.ball].into_iter().flatten() {
            sighting.age_s += seconds;
        }
        if duck.source == DuckSource::Sim {
            let head = &duck.link_poses[HEAD_LINK];
            let eye = place(head, SENSOR_M);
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
        let ball = self.ball.filter(|_| self.engine.playing() == Some(Play::KickBall)).map(|ball| [ball.at[0], ball.at[1]]);
        let is_up = matches!(duck.stop, None | Some(StopCause::Fell));
        CompanionInputs {
            e_stop: false,
            in_hand: duck.picked_up,
            fallen: duck.fallen,
            rising: duck.recovery.is_getting_up(),
            can_rise: is_up && duck.recovery != FallRecoveryBadge::Parked && duck.recovery != FallRecoveryBadge::Falling,
            balancing: duck.mode.is_balancing(),
            is_busy: duck.skill.is_some(),
            lean_rad: tilt(quat),
            place,
            heading,
            torso: quat,
            head_at: duck.link_poses[HEAD_LINK].pos.map(|v| v as f32),
            feet: feet(duck, place, heading),
            is_stock_body: duck.is_stock_body,
            gait: gait(duck),
            person: self.person,
            ball: self.ball,
            ground: ground(duck, place, heading, ball),
            listening: around.listening,
            thinking: around.thinking,
            speech: around.speech,
            shown: around.shown,
            beat: None,
        }
    }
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

/// What the depth sensor's zones say of the way ahead. `but` is a ball that is meant to be walked up to.
pub fn ground(duck: &DuckSnapshot, at: [f32; 2], heading: f32, but: Option<[f32; 2]>) -> Ground {
    let head = &duck.link_poses[HEAD_LINK];
    let eye = place(head, SENSOR_M);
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
            if but.is_some_and(|but| (point[0] as f32 - but[0]).hypot(point[1] as f32 - but[1]) < 3. * BALL_RADIUS_M) {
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
