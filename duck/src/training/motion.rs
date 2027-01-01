//! The motions that a behavior script asks for, as goals for the fourteen joints.
//!
//! A motion is thought of in terms of the body ([`Stance`]): how low it stands, how the legs swing and
//! how the soles are turned. The angles follow from that for the stock robot, Elvis himself
//! ([`fab_microduck::alpha`]): thighs and shins of 42 mm, knees that bend backwards. Each motion keeps
//! the balance by itself, from the IMU, while it runs.
//!
//! Whatever a motion asks for, [`Mover::step`] gives the joints only what an XL330 can follow: inside
//! their ranges, and no faster than the servo turns without a load.
use fab_microduck::control::CONTROL_PERIOD;
use fab_microduck::dynamixel::xl330;
use fab_microduck::policy_set::JointAxisMap;
use fab_microduck::JOINTS;
use std::f32::consts::TAU;

/// How far the goal of a joint may move in one control step, rad.
pub const MOST_TURN: f32 = xl330::NO_LOAD_RAD_S as f32 * CONTROL_PERIOD;
/// How far each joint may leave its standing angle, rad: each leg's hip yaw, roll and pitch, knee and
/// ankle, then the neck and the head's pitch, yaw and roll.
pub const REACH: [f32; JOINTS] = [0.7, 0.5, 1.1, 1.5, 1., 0.7, 0.5, 1.1, 1.5, 1., 0.6, 0.6, 0.9, 0.5];
/// What `kp_scale` may be. At 1 a servo has its factory gain.
const KP: [f32; 2] = [0.3, 2.25];
/// Half the angle between thigh and shin of the standing leg, and the length of both, m.
const KNEE: f32 = 0.507;
const LEG_M: f32 = 0.084;
/// A leg's height from hip to ankle when it stands, m.
pub const STANDS_M: f32 = 0.0735;
/// What one rad of lean and one rad/s of it turn the ankles by, at `kp_scale` 1.
const LEAN_GAIN: f32 = 0.35;
const RATE_GAIN: f32 = 0.05;
/// A motion blends from the last one over this many ticks where it has no say in that itself.
const BLEND: f32 = 12.;

/// What the duck feels, in one control step.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Obs {
    /// The angle between its up and the world's, rad.
    pub tilt: f32,
    /// Nose down is positive, and the right side down, rad.
    pub pitch: f32,
    pub roll: f32,
    /// Turned to the left since the start, rad. It counts on past half a turn.
    pub yaw: f32,
    pub pitch_rate: f32,
    pub roll_rate: f32,
    /// How much higher the body is than it stands at rest, m.
    pub height: f32,
    /// Over the ground, m/s.
    pub speed: f32,
    /// The left and the right foot bear a load.
    pub feet: [bool; 2],
    pub fallen: bool,
}
const _: () = assert!(size_of::<Obs>() <= 36 && !std::mem::needs_drop::<Obs>());

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum MotionKind {
    #[default]
    Balance,
    Crouch,
    Hop,
    Manual,
    OneFoot,
    Lean,
    Bow,
    Dance,
    Spin,
    Kick,
    Head,
    Pose,
}

impl MotionKind {
    pub const ALL: [Self; 12] = [
        Self::Balance, Self::Crouch, Self::Hop, Self::Manual, Self::OneFoot, Self::Lean, Self::Bow, Self::Dance, Self::Spin, Self::Kick, Self::Head, Self::Pose,
    ];

    pub fn name(self) -> &'static str {
        ["balance", "crouch", "hop", "manual", "one_foot", "lean", "bow", "dance", "spin", "kick", "head", "pose"][self as usize]
    }

    /// What it is asked with. Every motion knows its `ticks`, of 20 ms.
    pub fn arguments(self) -> &'static [&'static str] {
        match self {
            Self::Balance => &["ticks", "kp_scale"],
            Self::Crouch => &["depth", "ticks", "kp_scale"],
            Self::Hop => &["height_gain", "forward", "yaw", "ticks"],
            Self::Manual => &["pitch_target", "ticks", "pitch_kp", "ankle_kd"],
            Self::OneFoot => &["side", "lift", "roll_shift", "ticks"],
            Self::Lean => &["roll", "pitch", "ticks"],
            Self::Bow => &["depth", "head_pitch", "ticks"],
            Self::Dance => &["amp", "freq", "ticks"],
            Self::Spin => &["yaw", "hop", "ticks"],
            Self::Kick => &["side", "reach", "lift", "ticks"],
            Self::Head => &["neck", "pitch", "yaw", "roll", "ticks"],
            Self::Pose => &["hip_p", "knee", "ankle_p", "neck", "head_p", "ticks", "kp_scale"],
        }
    }

    /// It is made of a pose of the body and the head alone, which a robot that balances by itself can
    /// take. The others need its joints.
    pub fn is_pose(self) -> bool {
        matches!(self, Self::Balance | Self::Crouch | Self::Lean | Self::Bow | Self::Dance | Self::Head)
    }
}

/// A motion with its arguments in the order of [`MotionKind::arguments`].
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Motion {
    pub kind: MotionKind,
    pub args: [f32; 7],
}
const _: () = assert!(size_of::<Motion>() <= 32 && !std::mem::needs_drop::<Motion>());

impl Motion {
    fn ticks(&self) -> f32 {
        self.kind.arguments().iter().position(|name| *name == "ticks").map_or(1., |at| self.args[at])
    }
}

/// One leg, as it leaves its standing pose. All zero stands.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Leg {
    /// The hip lets the toes turn to the left, rad.
    yaw: f32,
    /// The foot goes to the left under the hip, rad.
    roll: f32,
    /// Shorter by this much, m.
    drop: f32,
    /// The foot goes behind the hip, rad.
    swing: f32,
    /// The toes point down, rad.
    foot: f32,
}

/// How the whole duck holds itself.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Stance {
    /// Left, right.
    legs: [Leg; 2],
    /// The torso's nose down over legs that stay, rad.
    pitch: f32,
    /// Neck and pitch with the nose down, yaw to the left, roll to the right, rad.
    head: [f32; 4],
    /// Joints turned on top, as `pose` asks: hip, knee, ankle.
    extra: [f32; 3],
}
const _: () = assert!(size_of::<Stance>() <= 72 && !std::mem::needs_drop::<Stance>());

fn mix(a: f32, b: f32, share: f32) -> f32 {
    a + (b - a) * share
}

impl Stance {
    fn even(leg: Leg) -> Self {
        Self { legs: [leg; 2], ..Self::default() }
    }

    /// Both legs so, wound up to turn the duck to the left: the toes to the right and the legs apart, the
    /// left one behind. As the legs go back together off the ground, they take him round.
    fn twisted(leg: Leg, yaw: f32) -> Self {
        Self { legs: [1.25, -1.25].map(|ahead| Leg { yaw: leg.yaw - yaw, swing: leg.swing + ahead * yaw.sin(), ..leg }), ..Self::default() }
    }

    fn swung(mut self, by: f32) -> Self {
        self.legs.iter_mut().for_each(|leg| leg.swing += by);
        self
    }

    fn blend(&self, to: &Self, share: f32) -> Self {
        let legs = [0, 1].map(|i| {
            let (a, b) = (&self.legs[i], &to.legs[i]);
            Leg { yaw: mix(a.yaw, b.yaw, share), roll: mix(a.roll, b.roll, share), drop: mix(a.drop, b.drop, share), swing: mix(a.swing, b.swing, share), foot: mix(a.foot, b.foot, share) }
        });
        Self { legs, pitch: mix(self.pitch, to.pitch, share), head: [0, 1, 2, 3].map(|i| mix(self.head[i], to.head[i], share)), extra: [0, 1, 2].map(|i| mix(self.extra[i], to.extra[i], share)) }
    }

    /// The joints' angles away from standing.
    fn joints(&self) -> [f32; JOINTS] {
        let mut out = [0.; JOINTS];
        for (i, leg) in self.legs.iter().enumerate() {
            let bend = ((STANDS_M - leg.drop) / LEG_M).clamp(0.1, 1.).acos() - KNEE;
            // About the duck's own left: the left leg's servos turn that way, the right's the other.
            let side = if i == 0 { 1. } else { -1. };
            out[5 * i] = -leg.yaw;
            out[5 * i + 1] = leg.roll;
            out[5 * i + 2] = side * (bend + leg.swing - self.pitch + self.extra[0]);
            out[5 * i + 3] = -side * (-2. * bend + self.extra[1]);
            out[5 * i + 4] = side * (bend - leg.swing + leg.foot + self.extra[2]);
        }
        let [neck, pitch, yaw, roll] = self.head;
        (out[10], out[11], out[12], out[13]) = (-neck, pitch, yaw, -roll);
        out
    }

    /// The pose of the head and the body (height in m, roll and pitch in rad), as a robot that balances
    /// by itself is asked for it. What is no number any more, after arguments beyond all measure, rests.
    fn pose(&self) -> ([f32; 4], [f32; 3]) {
        let [left, right] = &self.legs;
        let number = |value: f32| if value.is_finite() { value } else { 0. };
        (self.head.map(number), [-(left.drop + right.drop) / 2., -(left.roll + right.roll) / 2., self.pitch].map(number))
    }
}

/// What the joints are to do in one control step.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Goals {
    /// In [`fab_microduck::cad::Joint::ALL`]'s order, rad; `None` with the torque off.
    pub joints: Option<[f32; JOINTS]>,
    /// The servos' gain as a share of the factory's.
    pub kp: f32,
    /// The head's and the body's pose in this.
    pub head: [f32; 4],
    pub body: [f32; 3],
}
const _: () = assert!(size_of::<Goals>() <= 96 && !std::mem::needs_drop::<Goals>());

impl Goals {
    pub const LIMP: Self = Self { joints: None, kp: 0., head: [0.; 4], body: [0.; 3] };
}

/// Runs one motion after the other, each from where the last one was.
#[derive(Clone, Copy, Debug)]
pub struct Mover {
    motion: Motion,
    age: f32,
    ticks: f32,
    from: Stance,
    now: Stance,
    kp: f32,
    /// The goals sent last, away from standing.
    sent: [f32; JOINTS],
    /// A hop has left the ground, and has come back at that age.
    flew: bool,
    landed: Option<f32>,
    /// The joints' angles of a duck that stands.
    standing: [f32; JOINTS],
}

impl Default for Mover {
    fn default() -> Self {
        Self {
            motion: Motion::default(), age: 0., ticks: 0., from: Stance::default(), now: Stance::default(), kp: 1., sent: [0.; JOINTS], flew: false, landed: None,
            standing: JointAxisMap::real_hardware().standing_pose(),
        }
    }
}

impl Mover {
    pub fn is_through(&self) -> bool {
        self.age >= self.ticks
    }

    /// Starts a motion whose arguments are numbers. It lasts one tick at least.
    pub fn begin(&mut self, motion: Motion, most_ticks: f32) {
        *self = Self { motion, age: 0., ticks: motion.ticks().round().clamp(1., most_ticks), from: self.now, flew: false, landed: None, ..*self };
    }

    /// Keeps the balance, with nothing else to do.
    pub fn rest(&mut self) {
        if self.is_through() {
            if self.motion.kind == MotionKind::Balance && self.motion.args[1] == 1. {
                self.ticks = self.age + 1.;
            } else {
                self.begin(Motion { kind: MotionKind::Balance, args: [50., 1., 0., 0., 0., 0., 0.] }, 50.);
            }
        }
    }

    pub fn step(&mut self, obs: &Obs) -> Goals {
        self.age += 1.;
        let share = (self.age / self.ticks).min(1.);
        let smooth = |share: f32| { let share = share.clamp(0., 1.); share * share * (3. - 2. * share) };
        let quick = smooth(self.age / BLEND.min(self.ticks));
        let [a, b, c, d, e, _, g] = self.motion.args;
        let seconds = self.age * CONTROL_PERIOD;
        let mut holds = 1.;
        let mut kp = 1.;
        let stance = match self.motion.kind {
            MotionKind::Balance => {
                (kp, holds) = (b, b);
                self.from.blend(&Stance::default(), quick)
            }
            MotionKind::Crouch => {
                (kp, holds) = (c, c);
                self.from.blend(&Stance::even(Leg { drop: a, ..Leg::default() }), smooth(share))
            }
            MotionKind::Hop => {
                (kp, holds) = (KP[1], 0.);
                self.hop(a, b, c, obs)
            }
            MotionKind::Spin => {
                // Winds up on soles that stick, and pushes off before the legs go back.
                let winds = (self.ticks * 0.75).floor().max(1.);
                let low = Leg { drop: 0.012, ..Leg::default() };
                if self.age <= winds {
                    self.from.blend(&Stance::twisted(low, a), smooth(self.age / winds))
                } else {
                    (kp, holds) = (KP[1], 0.3);
                    let pops = self.age <= winds + 4.;
                    if pops { Stance::twisted(Leg { drop: 0.012 - 0.02 * b, foot: 0.5 * b, ..low }, a) } else { Stance::even(low) }
                }
            }
            MotionKind::Manual => {
                holds = 0.;
                kp = 1.6;
                // The edge that it stands on goes under the weight, and follows it as it tips.
                let edge = if a < 0. { -0.0287 } else { 0.0413 };
                let under = ((edge - 0.004) / STANDS_M).asin();
                let tips = obs.pitch - if a < 0. { -0.05 } else { 0.05 };
                let follow = (c * tips + d * obs.pitch_rate).clamp(-0.5, 0.5);
                self.from.blend(&Stance::even(Leg { swing: under, foot: a, ..Leg::default() }), quick).swung(-follow * quick)
            }
            MotionKind::OneFoot => {
                holds = 0.6;
                let (stands, way) = if a < 0. { (1, -1.) } else { (0, 1.) };
                // The body tips over the foot that stays. The other leg throws it there, then it is lifted.
                let over = Leg { roll: way * c, ..Leg::default() };
                let throws = self.age <= 5.;
                let mut to = Stance::even(over);
                to.legs[1 - stands] = if throws { Leg { drop: -0.0095, foot: 0.5, ..over } } else { Leg { drop: b, ..over } };
                to.head[3] = -way * 0.4;
                if throws { self.from.blend(&to, smooth(self.age / 5.)) } else { to }
            }
            MotionKind::Lean => self.from.blend(&Stance { legs: [Leg { roll: -a, swing: -0.5 * b, ..Leg::default() }; 2], pitch: b, ..Stance::default() }, smooth(share)),
            MotionKind::Bow => self.from.blend(&Stance { legs: [Leg { swing: -0.5 * a, ..Leg::default() }; 2], pitch: a, head: [b * 0.5, b, 0., 0.], ..Stance::default() }, smooth(share)),
            MotionKind::Dance => {
                let cycles = b * seconds;
                let phase = |cycles: f32| if cycles.is_finite() { cycles.rem_euclid(1.) * TAU } else { 0. };
                let (beat, half) = (phase(cycles), phase(cycles / 2.));
                let to = Stance { head: [0., 0.25 * beat.sin(), 0.35 * half.sin(), 0.], ..Stance::even(Leg { drop: a * (0.5 - 0.5 * beat.cos()), ..Leg::default() }) };
                self.from.blend(&to, quick)
            }
            MotionKind::Kick => {
                let (stands, way) = if a < 0. { (1, -1.) } else { (0, 1.) };
                let swing = (share * std::f32::consts::PI).sin();
                let mut to = Stance::even(Leg { roll: -way * 0.15 * swing, ..Leg::default() });
                to.legs[1 - stands] = Leg { roll: -way * 0.15 * swing, drop: c * swing, swing: -b * swing, ..Leg::default() };
                self.from.blend(&to, quick)
            }
            MotionKind::Head => self.from.blend(&Stance { head: [a, b, c, d], ..self.from }, smooth(self.age / e.clamp(1., self.ticks))),
            MotionKind::Pose => {
                (kp, holds) = (g, g);
                self.from.blend(&Stance { head: [d, e, 0., 0.], extra: [a, b, c], ..Stance::default() }, smooth(share))
            }
        };
        self.now = stance;
        self.kp += (kp.clamp(KP[0], KP[1]) - self.kp) * 0.5;
        let mut joints = stance.joints();
        if obs.feet != [false; 2] {
            // The soles push against the lean: toes down where the nose goes down.
            let holds = holds.clamp(0., 2.);
            let ankles = (holds * (LEAN_GAIN * obs.pitch + RATE_GAIN * obs.pitch_rate)).clamp(-0.3, 0.3);
            (joints[4], joints[9]) = (joints[4] + ankles, joints[9] - ankles);
        }
        for (i, joint) in joints.iter_mut().enumerate() {
            let goal = if joint.is_finite() { joint.clamp(-REACH[i], REACH[i]) } else { self.sent[i] };
            *joint = self.sent[i] + (goal - self.sent[i]).clamp(-MOST_TURN, MOST_TURN);
        }
        self.sent = joints;
        let (head, body) = stance.pose();
        Goals { joints: Some(std::array::from_fn(|i| self.standing[i] + joints[i])), kp: self.kp, head, body }
    }

    /// Pushes off with legs and toes, pulls the feet up while it flies, and gives way as it lands.
    fn hop(&mut self, gain: f32, forward: f32, yaw: f32, obs: &Obs) -> Stance {
        let in_air = obs.feet == [false; 2];
        self.flew |= in_air;
        if self.flew && !in_air && self.landed.is_none() {
            self.landed = Some(self.age);
        }
        match self.landed {
            None if !self.flew && self.age < 8. => Stance::twisted(Leg { drop: -0.0095, swing: forward, foot: gain, ..Leg::default() }, yaw),
            None => Stance::even(Leg { drop: 0.008, swing: -0.5 * forward, ..Leg::default() }),
            Some(at) => {
                let gives = Stance::even(Leg { drop: 0.012, ..Leg::default() });
                gives.blend(&Stance::default(), ((self.age - at) / BLEND).min(1.))
            }
        }
    }
}
