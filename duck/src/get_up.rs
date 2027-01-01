//! One click gets the duck up, whatever it does now: out of a stop, off the floor, out of its seat.
//!
//! [`GetUp::tick`] is a plain function of the newest snapshot and the time. It asks for one step, looks whether
//! that was done and goes on to the next, so a lost packet costs one more try and a fault ends it with its reason.
//! It never takes an emergency stop back by itself: whoever clicks does that, and a new stop ends it.
//!
//! The steps are those that MakepadOS's `DuckController` allows. Only Init leaves a stop. Once the duck holds
//! itself, Enable makes it balance if it is upright, and StandUp gets it off the floor. While a start is under way
//! it already tells that it holds itself, but keeps the fault of before until the start has succeeded.
use crate::link::{kind, ShortStr, SkillRequest};
use crate::types::{DuckSnapshot, DuckSource, FallRecoveryBadge, Notice, OperatorStop, UiCmd};
use fab_microduck::behavior::DuckMode;
use fab_microduck::imu::{normalized, tilt};
use std::fmt::Write;

/// How soon a step that did nothing is asked for again, s. The stock system runs a program for each.
const AGAIN: f64 = 0.3;
const AGAIN_BRIDGE: f64 = 3.;
/// What the duck tells may be from before a command for this long, s.
const SETTLES: f64 = 0.15;
/// When StandUp may have got lost, s. Asked twice, the duck may refuse the second one as it is busy with the first.
const STAND_UP_AGAIN: f64 = 2.;
/// Without any progress for this long it gives up, s.
const GIVES_UP: f64 = 6.;
/// So many starts may fail for what can pass, such as a servo that did not answer.
const TRIES: u8 = 4;
/// Leaning further than this it is not put to balance, rad.
const LEANS: f32 = std::f32::consts::FRAC_PI_4;

const CANNOT_RISE: &str = "He cannot get up from the floor by himself now. Set him on his feet, then click Get Up.";

/// The joints by the names that the robot has for them, in the order of [`DuckSnapshot::servo_health`].
const SERVO_NAMES: [&str; fab_microduck::SERVOS] = [
    "left_hip_yaw", "left_hip_roll", "left_hip_pitch", "left_knee", "left_ankle", "right_hip_yaw", "right_hip_roll", "right_hip_pitch",
    "right_knee", "right_ankle", "neck_pitch", "head_pitch", "head_yaw", "head_roll", "mouth",
];

/// What a robot says it stopped for, out of `limited_by`: `out_of_range: head_yaw`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Trouble<'a> {
    name: &'a str,
    servo: Option<&'a str>,
}

impl<'a> Trouble<'a> {
    /// `None` for what only limits a duck that is well.
    pub fn of(duck: &'a DuckSnapshot) -> Option<Self> {
        let told = duck.telemetry.limited_by.as_str();
        let (name, servo) = told.split_once(": ").map_or((told, None), |(name, servo)| (name, Some(servo)));
        let passes = matches!(
            name,
            "emergency_stop" | "fell" | "stand_up_failed" | "servo_lost" | "servo_dropped" | "watchdog_tripped" | "goal_refused" | "stays_stiff"
                | "imu_lost" | "policy_failed" | "not_off" | "not_admitted" | "not_started"
        );
        let trouble = Self { name, servo };
        (passes || trouble.needs_a_hand()).then_some(trouble)
    }

    /// No further try helps before somebody has done something about it.
    fn needs_a_hand(self) -> bool {
        matches!(self.name, "out_of_range" | "too_hot" | "soc_too_hot" | "too_low_voltage" | "too_high_voltage" | "servo_alert" | "wrong_servo" | "face_button")
    }

    pub fn is_fall(self) -> bool {
        matches!(self.name, "fell" | "stand_up_failed")
    }

    /// Somebody wanted the stop: nothing is wrong.
    pub fn is_stop(self) -> bool {
        self.name == "emergency_stop"
    }

    /// Says what is wrong and what to do about it.
    pub fn explain(self, duck: &DuckSnapshot, out: &mut String) {
        let joint = match self.servo {
            Some("mouth") => "beak".into(),
            Some(servo) => servo.replace('_', " "),
            None => "a joint".into(),
        };
        let health = self.servo.and_then(|servo| SERVO_NAMES.iter().position(|name| *name == servo)).map(|i| &duck.servo_health[i]);
        let _ = match (self.name, health) {
            ("emergency_stop", _) => write!(out, "Stopped, motors off. Click Get Up to stand, or Resume to only clear the stop."),
            ("fell", _) => write!(out, "Elvis fell. Click Get Up, or set him upright first."),
            ("stand_up_failed", _) => write!(out, "He could not get up by himself. Set him on his feet, then click Get Up."),
            ("out_of_range", Some(servo)) => write!(out, "Can't start: {joint} is turned too far ({:.0}°). Gently straighten it, then click Get Up.", servo.angle_rad.to_degrees()),
            ("out_of_range", None) => write!(out, "Can't start: {joint} is turned too far. Gently straighten it, then click Get Up."),
            ("too_hot", Some(servo)) => write!(out, "Too hot: {joint} is at {:.0} °C. Let him cool down, then click Get Up.", servo.temp_c),
            ("too_hot", None) => write!(out, "A motor is too hot. Let him cool down, then click Get Up."),
            ("soc_too_hot", _) => write!(out, "His computer is too hot. Let him cool down, then click Get Up."),
            ("too_low_voltage", _) => write!(out, "The battery is too low. Charge or swap it, then click Get Up."),
            ("too_high_voltage", _) => write!(out, "The motors get too much voltage. Check the power supply, then click Get Up."),
            ("face_button", _) => write!(out, "Stopped by the button on his face. Let go of it, then click Get Up."),
            ("servo_alert", _) => write!(out, "The {joint} motor reports a fault. Switch him off and on, then click Get Up."),
            ("wrong_servo", _) => write!(out, "The {joint} motor is not set up as expected. Check it before you start him."),
            ("not_off", _) => write!(out, "Careful: the {joint} motor may still push. Keep your hands off, or cut the power."),
            ("imu_lost", _) => write!(out, "He lost his sense of balance (no IMU data). Click Get Up to try again."),
            ("policy_failed", _) => write!(out, "His walking program failed. Click Get Up to try again."),
            _ if self.servo.is_some() => write!(out, "The {joint} motor does not answer properly. Check its cable, then click Get Up."),
            _ => write!(out, "The motors did not start. Check their cables, then click Get Up."),
        };
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Goal {
    /// Out of the stop, holding itself.
    Hold,
    Stand,
    /// Standing first, and then this.
    Do(SkillRequest),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    Init,
    Enable,
    StandUp,
    /// Out of its seat.
    Rise,
    /// The simulator puts it on its feet.
    Reset,
}

/// What to do now.
#[derive(Debug, PartialEq)]
pub enum Turn {
    Wait,
    Send(UiCmd),
    Done(Option<SkillRequest>),
    /// It is over, and why.
    Failed(String),
}

/// A duck on its way up.
#[derive(Clone, Copy, Debug)]
pub struct GetUp {
    goal: Goal,
    /// The robot's session that it was asked for in.
    session: u32,
    /// What the robot told before the first step: its reason may be long mended.
    before: ShortStr<40>,
    /// The last step and when it was asked for.
    step: Option<(Step, f64)>,
    inits: u8,
    /// StandUp was asked for twice.
    repeats: bool,
    /// The last progress, s.
    since: f64,
}

impl GetUp {
    pub fn new(goal: Goal, duck: &DuckSnapshot, now: f64) -> Self {
        Self { goal, session: duck.session, before: duck.telemetry.limited_by, step: None, inits: 0, repeats: false, since: now }
    }

    pub fn goal(&self) -> Goal {
        self.goal
    }

    /// Another click while it is on its way: to there, and nothing is begun anew.
    pub fn aim(&mut self, goal: Goal) {
        if goal != Goal::Hold {
            self.goal = goal;
        }
    }

    fn ask(&mut self, step: Step, now: f64) -> Turn {
        if self.step.is_none_or(|(last, _)| last != step) {
            self.since = now;
        }
        self.step = Some((step, now));
        Turn::Send(match step {
            Step::Init => UiCmd::Init,
            Step::Enable => UiCmd::Enable,
            Step::StandUp => UiCmd::Skill(SkillRequest::StandUp),
            Step::Rise => UiCmd::Skill(SkillRequest::SitToggle),
            Step::Reset => UiCmd::Reset,
        })
    }

    fn fail(duck: &DuckSnapshot, otherwise: &str) -> Turn {
        let mut why = String::new();
        match Trouble::of(duck).filter(|trouble| !trouble.is_stop()) {
            Some(trouble) => trouble.explain(duck, &mut why),
            None => why.push_str(otherwise),
        }
        Turn::Failed(why)
    }

    /// Looks at the newest snapshot. Call it every frame until it is done or has failed.
    pub fn tick(&mut self, now: f64, duck: &DuckSnapshot) -> Turn {
        let live = duck.source == DuckSource::LiveLink;
        if live && (!duck.connected || duck.session != self.session) {
            return Turn::Failed("The link was interrupted. Click Get Up again when the robot is back.".into());
        }
        let trouble = Trouble::of(duck);
        let gets_up = duck.recovery.is_getting_up() || duck.telemetry.policy_mode.as_str() == "stand_up";
        if now - self.since > GIVES_UP {
            // One that still tries is not disturbed.
            return if gets_up { Turn::Done(None) } else { Self::fail(duck, "He does not react. Check his power and motors, then click Get Up again.") };
        }
        // The link has not dropped the stop yet, and would refuse an Init.
        if live && duck.operator_stop != OperatorStop::None || gets_up || duck.recovery == FallRecoveryBadge::Falling {
            return Turn::Wait;
        }
        if !duck.mode.has_torque() {
            return self.start(now, duck, trouble);
        }
        // A start is under way, or it gets up after a fall by itself.
        if trouble.is_some() {
            return Turn::Wait;
        }
        if self.goal == Goal::Hold {
            return Turn::Done(None);
        }
        self.raise(now, duck)
    }

    /// Without torque: Init until it holds itself.
    fn start(&mut self, now: f64, duck: &DuckSnapshot, trouble: Option<Trouble>) -> Turn {
        let live = duck.source == DuckSource::LiveLink;
        if matches!(self.step, Some((Step::Enable | Step::StandUp | Step::Rise | Step::Reset, _))) {
            // The simulated duck lies limp between two tries.
            let is_over = live || duck.stop.is_some() || duck.recovery == FallRecoveryBadge::Parked;
            return if is_over { Self::fail(duck, CANNOT_RISE) } else { Turn::Wait };
        }
        let waited = self.step.map_or(f64::INFINITY, |(_, at)| now - at);
        let is_due = waited >= if duck.is_bridge { AGAIN_BRIDGE } else { AGAIN };
        let needs_a_hand = trouble.is_some_and(Trouble::needs_a_hand);
        // What it told before may be mended: that counts only once it still tells it after two starts.
        let is_new = duck.telemetry.limited_by != self.before;
        if self.inits > 0 && needs_a_hand && (is_new || is_due && self.inits >= 2) {
            return Self::fail(duck, "");
        }
        let refused = duck.notice == Notice::Refused(kind::INIT) && waited >= SETTLES;
        if duck.is_bridge && refused || is_due && self.inits >= TRIES && (refused || trouble.is_some_and(|trouble| !trouble.is_stop() && !trouble.is_fall())) {
            return Self::fail(duck, "The robot refused to start its motors. Check its power, then click Get Up again.");
        }
        if !is_due {
            return Turn::Wait;
        }
        self.inits = self.inits.saturating_add(1);
        self.ask(Step::Init, now)
    }

    /// With torque: onto its feet, and then what was asked for.
    fn raise(&mut self, now: f64, duck: &DuckSnapshot) -> Turn {
        let live = duck.source == DuckSource::LiveLink;
        let told = duck.telemetry.policy_mode.as_str();
        if duck.skill == Some(SkillRequest::SitToggle) || told == "sitstand" {
            // Asked twice it would sit down again.
            return if matches!(self.step, Some((Step::Rise, _))) { Turn::Wait } else { self.ask(Step::Rise, now) };
        }
        let lies = duck.fallen || normalized(duck.body_imu.quat_wxyz).map_or(0., tilt) > LEANS;
        if duck.mode.is_balancing() && !lies {
            return Turn::Done(if let Goal::Do(skill) = self.goal { Some(skill) } else { None });
        }
        // The built-in gait never gets up from the floor.
        let needs_reset = lies && !live && duck.policy.loaded == 0;
        match self.step {
            Some((Step::Reset, _)) => Turn::Wait,
            _ if needs_reset => self.ask(Step::Reset, now),
            Some((Step::StandUp | Step::Enable, at)) if now - at < SETTLES => Turn::Wait,
            Some((Step::StandUp, at)) => {
                if matches!(duck.notice, Notice::Refused(kind::SKILL) | Notice::NeedsPolicy(_)) && !self.repeats {
                    return Self::fail(duck, CANNOT_RISE);
                }
                if live && !duck.is_bridge && !self.repeats && now - at >= STAND_UP_AGAIN {
                    self.repeats = true;
                    return self.ask(Step::StandUp, now);
                }
                Turn::Wait
            }
            _ if lies => self.ask(Step::StandUp, now),
            Some((Step::Enable, _)) if duck.telemetry.limited_by.as_str() == "not_upright" => self.ask(Step::StandUp, now),
            Some((Step::Enable, _)) if duck.notice == Notice::Refused(kind::ENABLE) => Self::fail(duck, "The robot has no walking program to stand with. Load its policies first."),
            Some((Step::Enable, at)) if now - at < if duck.is_bridge { AGAIN_BRIDGE } else { AGAIN } => Turn::Wait,
            _ => self.ask(Step::Enable, now),
        }
    }
}

/// What keeps a robot down, if it lies or is without torque for a reason of its own.
pub fn what_holds(duck: &DuckSnapshot) -> Option<Trouble<'_>> {
    let is_down = duck.mode == DuckMode::EmergencyStop || duck.mode == DuckMode::Limp || duck.fallen;
    Trouble::of(duck).filter(|trouble| duck.source == DuckSource::LiveLink && duck.connected && (is_down || trouble.name == "not_off") && !trouble.is_stop())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::daemon::sim::SimTransport;
    use std::path::PathBuf;
    use std::sync::Arc;

    const INIT: Turn = Turn::Send(UiCmd::Init);
    const ENABLE: Turn = Turn::Send(UiCmd::Enable);
    const STAND_UP: Turn = Turn::Send(UiCmd::Skill(SkillRequest::StandUp));
    const SIT_TOGGLE: Turn = Turn::Send(UiCmd::Skill(SkillRequest::SitToggle));

    fn robot(mode: DuckMode, limited_by: &str) -> DuckSnapshot {
        let mut duck = DuckSnapshot { session: 1, connected: true, mode, ..DuckSnapshot::new(DuckSource::LiveLink) };
        duck.telemetry.limited_by.set(limited_by);
        duck
    }

    fn why(turn: Turn) -> String {
        let Turn::Failed(why) = turn else { panic!("{turn:?}") };
        why
    }

    #[test]
    fn a_limp_robot_is_started_and_then_balances() {
        let limp = robot(DuckMode::Limp, "none");
        let mut up = GetUp::new(Goal::Do(SkillRequest::KickLeft), &limp, 0.);
        // Again where nothing came of it, but not at once.
        assert_eq!([0., 0.1, 0.31].map(|now| up.tick(now, &limp)), [INIT, Turn::Wait, INIT]);
        let held = robot(DuckMode::Idle, "none");
        assert_eq!([0.4, 0.5, 0.75].map(|now| up.tick(now, &held)), [ENABLE, Turn::Wait, ENABLE]);
        assert_eq!(up.tick(1., &robot(DuckMode::Stand, "none")), Turn::Done(Some(SkillRequest::KickLeft)));
    }

    #[test]
    fn a_stopped_robot_is_started_once_the_link_has_dropped_the_stop() {
        let mut stopped = robot(DuckMode::EmergencyStop, "emergency_stop");
        stopped.operator_stop = OperatorStop::Holds;
        let mut up = GetUp::new(Goal::Stand, &stopped, 0.);
        assert_eq!(up.tick(0., &stopped), Turn::Wait);
        stopped.operator_stop = OperatorStop::None;
        assert_eq!(up.tick(0.1, &stopped), INIT);
        // It tells that it holds itself as soon as the start begins, and would still refuse an Enable.
        assert_eq!(up.tick(0.15, &robot(DuckMode::Idle, "emergency_stop")), Turn::Wait);
        assert_eq!(up.tick(0.3, &robot(DuckMode::Idle, "none")), ENABLE);
        assert_eq!(up.tick(2., &robot(DuckMode::Stand, "none")), Turn::Done(None));
        // To resume is no more than that.
        let mut free = GetUp::new(Goal::Hold, &stopped, 0.);
        assert_eq!((free.tick(0., &stopped), free.tick(0.3, &robot(DuckMode::Idle, "none"))), (INIT, Turn::Done(None)));
    }

    #[test]
    fn a_robot_on_the_floor_gets_up_from_it() {
        let lying = |mode, limited_by| DuckSnapshot { fallen: true, ..robot(mode, limited_by) };
        let fell = lying(DuckMode::EmergencyStop, "fell");
        let mut up = GetUp::new(Goal::Stand, &fell, 0.);
        assert_eq!((up.tick(0., &fell), up.tick(0.2, &lying(DuckMode::Idle, "none"))), (INIT, STAND_UP));
        let mut rising = lying(DuckMode::Stand, "none");
        rising.telemetry.policy_mode.set("stand_up");
        assert_eq!(up.tick(2., &rising), Turn::Wait);
        assert_eq!(up.tick(4., &robot(DuckMode::Stand, "none")), Turn::Done(None));

        // One that leans too far to balance says so only when it is asked to.
        let held = robot(DuckMode::Idle, "none");
        let mut up = GetUp::new(Goal::Stand, &held, 0.);
        assert_eq!((up.tick(0., &held), up.tick(1., &robot(DuckMode::Idle, "not_upright"))), (ENABLE, STAND_UP));
        // And it may not know how to get up.
        let refused = DuckSnapshot { notice: Notice::Refused(kind::SKILL), ..held };
        assert_eq!(why(up.tick(1.3, &refused)), CANNOT_RISE);
    }

    #[test]
    fn a_seated_robot_rises_and_is_asked_once() {
        let mut sits = robot(DuckMode::Stand, "none");
        sits.telemetry.policy_mode.set("sitstand");
        let mut up = GetUp::new(Goal::Stand, &sits, 0.);
        assert_eq!([0., 1., 3.].map(|now| up.tick(now, &sits)), [SIT_TOGGLE, Turn::Wait, Turn::Wait]);
        assert_eq!(up.tick(3.2, &robot(DuckMode::Stand, "none")), Turn::Done(None));
    }

    #[test]
    fn what_needs_a_hand_ends_it_and_is_explained() {
        let limp = robot(DuckMode::Limp, "none");
        let mut bent = robot(DuckMode::Limp, "out_of_range: head_yaw");
        bent.servo_health[12].angle_rad = 2.;
        let mut up = GetUp::new(Goal::Stand, &limp, 0.);
        assert_eq!(up.tick(0., &limp), INIT);
        assert_eq!(why(up.tick(0.1, &bent)), "Can't start: head yaw is turned too far (115°). Gently straighten it, then click Get Up.");
        // The same as before the click may have been mended since: only the robot knows.
        let mut up = GetUp::new(Goal::Stand, &bent, 0.);
        assert_eq!([0., 0.2, 0.31].map(|now| up.tick(now, &bent)), [INIT, Turn::Wait, INIT]);
        assert!(why(up.tick(0.7, &bent)).contains("head yaw"));
        for (told, says) in [("too_hot: left_knee", "left knee"), ("too_low_voltage", "battery"), ("face_button", "button on his face"), ("fell", "Elvis fell")] {
            let duck = robot(DuckMode::EmergencyStop, told);
            let mut out = String::new();
            what_holds(&duck).unwrap().explain(&duck, &mut out);
            assert!(out.contains(says) && out.contains("Get Up"), "{out}");
        }
        // None of these is a fault, nor a stop that somebody wanted.
        for told in ["", "none", "deadman", "deadman, accel", "held", "limp", "emergency_stop"] {
            assert_eq!(what_holds(&robot(DuckMode::Limp, told)), None, "{told}");
        }
    }

    #[test]
    fn it_ends_with_the_link_and_when_nothing_happens() {
        let limp = robot(DuckMode::Limp, "none");
        for gone in [DuckSnapshot { connected: false, ..limp }, DuckSnapshot { session: 2, ..limp }] {
            assert!(why(GetUp::new(Goal::Stand, &limp, 0.).tick(0., &gone)).contains("interrupted"));
        }
        let mut up = GetUp::new(Goal::Stand, &limp, 0.);
        let ends = (0..100).map(|i| f64::from(i) * 0.1).find(|now| matches!(up.tick(*now, &limp), Turn::Failed(_)));
        assert!(ends.is_some_and(|at| (6. ..6.3).contains(&at)), "{ends:?}");
        // One that falls on its way up is not started again and again.
        let held = robot(DuckMode::Idle, "none");
        let mut up = GetUp::new(Goal::Stand, &held, 0.);
        assert_eq!(up.tick(0., &held), ENABLE);
        assert!(why(up.tick(1., &robot(DuckMode::EmergencyStop, "fell"))).contains("fell"));
    }

    #[test]
    fn the_simulated_duck_gets_up_from_a_stop_from_limp_and_from_its_seat() {
        let ways = [SimTransport::emergency_stop as fn(&mut SimTransport), |sim| sim.command(UiCmd::Relax), |sim| sim.command(UiCmd::Init), |sim| sim.command(UiCmd::Skill(SkillRequest::SitToggle)), |sim| sim.command(UiCmd::DropFront)];
        for (prepare, wait) in ways.into_iter().flat_map(|way| [(way, 1), (way, 100)]) {
            let mut sim = SimTransport::new(Arc::default(), PathBuf::new()).unwrap();
            (0..25).for_each(|_| sim.step());
            prepare(&mut sim);
            // Without torque it falls over meanwhile.
            (0..wait).for_each(|_| sim.step());
            let mut up = GetUp::new(Goal::Stand, &sim.snapshot, 0.);
            let done = (0..300).find_map(|step| {
                match up.tick(f64::from(step) * 0.02, &sim.snapshot) {
                    Turn::Send(command) => sim.command(command),
                    Turn::Wait => {}
                    end => return Some(end),
                }
                sim.step();
                None
            });
            assert_eq!(done, Some(Turn::Done(None)));
            assert_eq!((sim.snapshot.mode, sim.snapshot.operator_stop, sim.snapshot.skill), (DuckMode::Stand, OperatorStop::None, None));
        }
    }
}
