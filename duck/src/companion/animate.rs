//! The duck's own life, once the operator lets it loose: it looks around, wanders, tries to pick things up, plays
//! and sits down for a while, one after the other and never twice the same. It wishes for movements as a game does,
//! see [`Wish`]; what may be done of them is for [`super::CompanionEngine`] to say.
//!
//! Without a depth sensor nothing tells it where the floor ends. Then it walks a few steps at a time, and turns back
//! to where it began before it is far from there.
use super::gaze::{look, Head};
use super::play_modes::{Look, Way, Wish};
use super::{wrap, CompanionInputs, Cue, Outcome, Sighting};
use crate::link::SkillRequest;
use crate::types::Emotion;
use std::f32::consts::TAU;

/// The speeds with which it strolls. The trained policies stand still when asked for less than about 0.25 m/s, or
/// for a turn on the spot of less than 1.2 rad/s.
pub const STROLL: super::Gait = super::Gait { cruise: 0.38, slow: 0.3, turn: 1.2 };
/// How long it turns and walks at a time, s, at least and at most.
const TURN_S: [f32; 2] = [0.6, 1.4];
const WALK_S: [f32; 2] = [1., 2.5];
/// From here on it turns back to where it began, m, and must look there this well before it walks on, rad.
const HOME_M: f32 = 0.8;
const HOME_RAD: f32 = 0.7;
/// So many turns in a row; then it may not be turning at all.
const TURNS: u8 = 4;
/// It picks at what lies this near before it, m, and is there when a place is this near.
const PICK_M: f32 = 0.24;
const THERE_M: f32 = 0.12;
/// The longest way to one place, s, and how long it then leaves such places alone.
const GO_S: f32 = 15.;
const SHUNS_S: f32 = 25.;
/// It picks after that many other things at the latest.
const PICKS_AFTER: u8 = 3;
/// How long it lies before it asks to get up, how long each try may take, s, and how many there are.
const LIES_S: f32 = 1.5;
const RISES_S: f32 = 8.;
const RISES: u8 = 3;
/// It has got up when it stood for so long, s.
const STOOD_S: f32 = 5.;
/// Below the first it rests its legs, and above the second it goes on: the pack's volts and percent; and the same
/// for the hottest motor the other way round, °C.
const PACK_V: [f32; 2] = [6.8, 7.1];
const PACK_PCT: [f32; 2] = [15., 20.];
const MOTOR_C: [f32; 2] = [52., 47.];
/// A suggestion older than that is of another moment, s.
const IDEA_S: f32 = 20.;

/// What only matters to a duck that lives by itself.
#[derive(Clone, Copy, Debug, Default)]
pub struct Alone {
    /// It may walk about, and do what takes its legs.
    pub roams: bool,
    /// Lying, it may ask to get up: nobody has relaxed it on purpose.
    pub may_rise: bool,
    /// Something else walks it just now.
    pub is_taken: bool,
    /// It has a depth sensor: it walks only over floor that this one sees.
    pub has_tof: bool,
    pub sits: bool,
    /// Zero where it is not measured.
    pub pack_v: f32,
    pub pack_pct: f32,
    pub motor_c: f32,
    /// Where there is more of the room to see, and a small thing on the floor.
    pub frontier: Option<Sighting>,
    pub thing: Option<Sighting>,
}

/// What it may do next.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Idea {
    Look,
    Wander,
    Pick,
    Kick,
    Sit,
    Greet,
    Bounce,
}

impl Idea {
    /// Those that a model may choose.
    pub const CHOICES: [Self; 6] = [Self::Look, Self::Wander, Self::Pick, Self::Kick, Self::Sit, Self::Greet];

    pub fn name(self) -> &'static str {
        match self {
            Self::Look => "look",
            Self::Wander => "wander",
            Self::Pick => "pick",
            Self::Kick => "kick",
            Self::Sit => "sit",
            Self::Greet => "greet",
            Self::Bounce => "bounce",
        }
    }
}

/// Why it keeps still, or its legs do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rest {
    Operator,
    Waits,
    Limp,
    Rouses,
    InHand,
    Fallen,
    CannotRise,
    Battery,
    Hot,
}

impl Rest {
    pub fn words(self) -> &'static str {
        match self {
            Self::Operator => "paused: you drive",
            Self::Waits => "waiting a moment",
            Self::Limp => "limp: press Init to let it look around",
            Self::Rouses => "standing up",
            Self::InHand => "paused: held in a hand",
            Self::Fallen => "getting up",
            Self::CannotRise => "paused: it lies there, put it on its feet",
            Self::Battery => "looking around, legs paused: the battery is low",
            Self::Hot => "looking around, legs paused: the motors are hot",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Stage {
    Look,
    Turn,
    /// A breath between turning and walking.
    Pause,
    Walk,
    /// To a place, and then it picks there.
    Go([f32; 3], bool),
    Aim([f32; 3]),
    Pick,
    Inspect,
    Kick,
    Ball,
    Sit,
    Rise,
    Bounce,
    Greet,
}

#[derive(Clone, Copy, Debug)]
pub struct Animate {
    /// Xorshift state.
    dice: u32,
    stage: Stage,
    /// In this stage, and how long it lasts, s.
    stage_s: f32,
    lasts_s: f32,
    /// Where it looks, until when, and how it feels about it.
    gaze: Head,
    gaze_in: f32,
    feel: Emotion,
    body: [f32; 3],
    /// Which way it turns or walks: 1 to the left and -1 to the right, and rad in the room.
    side: f32,
    heading: f32,
    turns: u8,
    /// From where it began, as far as its steps tell, m.
    strayed: [f32; 2],
    way: Way,
    shuns_s: f32,
    last: Idea,
    /// Other things done since it last picked.
    others: u8,
    /// A skill was asked for in this stage.
    has_asked: bool,
    /// It was told to sit down, and not yet to get up.
    is_seated: bool,
    /// Skills that the duck has refused, a bit each, and that it does not walk.
    refused: u8,
    stays: bool,
    idea: Option<(Idea, f32)>,
    /// What it does now was the model's idea.
    chosen: Option<Idea>,
    /// The engine is to play with the ball for it, and is doing so.
    pub wants_ball: bool,
    pub plays_ball: bool,
    weak: Option<Rest>,
    rest: Option<Rest>,
    lies_s: f32,
    stood_s: f32,
    rises: u8,
}

impl Animate {
    pub fn new(seed: u32) -> Self {
        let mut out = Self {
            // Xorshift stays at 0 for ever.
            dice: (seed ^ 0x9e37_79b9).max(1), stage: Stage::Look, stage_s: 0., lasts_s: 2., gaze: [0.; 4], gaze_in: 0., feel: Emotion::Curious, body: [0.; 3],
            side: 1., heading: 0., turns: 0, strayed: [0.; 2], way: Way::default(), shuns_s: 0., last: Idea::Look, others: 0, has_asked: false, is_seated: false,
            refused: 0, stays: false, idea: None, chosen: None, wants_ball: false, plays_ball: false, weak: None, rest: None, lies_s: 0., stood_s: 0., rises: 0,
        };
        (0..3).for_each(|_| _ = out.roll());
        out
    }

    /// From 0 to 1.
    fn roll(&mut self) -> f32 {
        self.dice ^= self.dice << 13;
        self.dice ^= self.dice >> 17;
        self.dice ^= self.dice << 5;
        self.dice as f32 / u32::MAX as f32
    }

    fn between(&mut self, [least, most]: [f32; 2]) -> f32 {
        least + (most - least) * self.roll()
    }

    fn either(&mut self) -> f32 {
        if self.roll() < 0.5 { 1. } else { -1. }
    }

    fn enter(&mut self, stage: Stage, lasts_s: f32) {
        (self.stage, self.stage_s, self.lasts_s, self.has_asked) = (stage, 0., lasts_s, false);
    }

    fn look_around(&mut self) {
        let lasts = self.between([2., 4.]);
        self.enter(Stage::Look, lasts);
        (self.gaze_in, self.chosen, self.turns) = (0., None, 0);
        let moods = [Emotion::Curious, Emotion::Curious, Emotion::Happy, Emotion::Alert, Emotion::Neutral];
        self.feel = moods[(self.roll() * 4.99) as usize];
    }

    /// The model's idea of what to do next. It is done when what is under way is over.
    pub fn suggest(&mut self, idea: Idea) {
        self.idea = Some((idea, 0.));
    }

    /// The duck cannot do that.
    pub fn refuse(&mut self, skill: SkillRequest) {
        self.refused |= 1 << skill as u8;
        if skill == SkillRequest::SitToggle {
            self.is_seated = false;
        }
        self.look_around();
    }

    pub fn refuse_walk(&mut self) {
        self.stays = true;
        self.look_around();
    }

    fn can(&self, skill: SkillRequest) -> bool {
        self.refused & 1 << skill as u8 == 0
    }

    /// Somebody wants something of the duck, or it may not do anything now: it goes on with a look around.
    pub fn pause(&mut self, rest: Option<Rest>) {
        self.rest = rest;
        if !matches!(self.stage, Stage::Look | Stage::Sit) {
            self.look_around();
        }
    }

    /// The ball game is over.
    pub fn end_ball(&mut self) {
        if std::mem::take(&mut self.plays_ball) {
            self.look_around();
        }
    }

    pub fn last(&self) -> Idea {
        self.last
    }

    /// What it does, in a few words.
    pub fn words(&self) -> &'static str {
        if let Some(rest) = self.rest.or(self.weak) {
            return rest.words();
        }
        match self.stage {
            _ if self.plays_ball => "playing with the ball",
            Stage::Look => "looking around",
            Stage::Turn | Stage::Pause | Stage::Walk | Stage::Go(_, false) => "roaming",
            Stage::Go(_, true) => "going to see what lies there",
            Stage::Aim(_) => "eyeing a spot on the floor",
            Stage::Pick => "trying ground pick",
            Stage::Inspect => "inspecting",
            Stage::Kick | Stage::Ball => "kicking",
            Stage::Sit => "sitting for a while",
            Stage::Rise => "getting up from its seat",
            Stage::Bounce => "bouncing for joy",
            Stage::Greet => "greeting",
        }
    }

    /// The model's idea that it follows now.
    pub fn chosen(&self) -> Option<Idea> {
        self.chosen.filter(|_| self.rest.is_none())
    }

    /// The legs carried it so far in this step.
    pub fn went(&mut self, forward: f32, heading: f32, seconds: f32) {
        if heading.is_finite() {
            self.strayed[0] += forward * heading.cos() * seconds;
            self.strayed[1] += forward * heading.sin() * seconds;
        }
    }

    /// Whether it is to ask its legs to get up. Call it in every step: it counts how long the duck lies.
    pub fn rise(&mut self, i: &CompanionInputs, seconds: f32) -> Option<SkillRequest> {
        if !i.fallen {
            self.stood_s = if i.balancing && !i.in_hand { self.stood_s + seconds } else { 0. };
            self.lies_s = 0.;
            if self.stood_s > STOOD_S {
                self.rises = 0;
            }
            return None;
        }
        (self.stood_s, self.is_seated) = (0., false);
        // In a hand, or while its legs already try, there is nothing to ask for.
        self.lies_s = if i.in_hand || i.rising { 0. } else { self.lies_s + seconds };
        let waits = if self.rises == 0 { LIES_S } else { RISES_S };
        if !i.alone.roams || !i.alone.may_rise || self.lies_s < waits {
            return None;
        }
        if self.rises >= RISES {
            self.rises = RISES + 1;
            return None;
        }
        (self.rises, self.lies_s) = (self.rises + 1, 0.);
        Some(SkillRequest::StandUp)
    }

    /// Why its legs must rest, until that is clearly over.
    fn weakness(&self, alone: &Alone) -> Option<Rest> {
        let limit = |rest: Rest| usize::from(self.weak == Some(rest));
        let is_low = |measured: f32, limits: [f32; 2]| measured > 0. && measured < limits[limit(Rest::Battery)];
        match () {
            _ if is_low(alone.pack_v, PACK_V) || is_low(alone.pack_pct, PACK_PCT) => Some(Rest::Battery),
            _ if alone.motor_c > MOTOR_C[limit(Rest::Hot)] => Some(Rest::Hot),
            _ => None,
        }
    }

    /// Whether its legs need no rest and may be used; also asked while the engine plays with the ball for it.
    pub fn may_play_on(&mut self, alone: &Alone) -> bool {
        // Where its legs rest anyway there is nothing to tell.
        self.weak = self.weakness(alone).filter(|_| alone.roams);
        alone.roams && self.weak.is_none()
    }

    /// What to do next, if the model has no idea: often a walk, and never long without a pick.
    fn think(&mut self, i: &CompanionInputs) -> Idea {
        let dice = self.roll();
        let idea = match () {
            _ if self.others >= PICKS_AFTER => Idea::Pick,
            _ if i.person.is_some_and(|person| person.age_s < 1.) && self.last != Idea::Greet && dice < 0.25 => Idea::Greet,
            _ if dice < 0.5 => Idea::Wander,
            _ if dice < 0.72 => Idea::Pick,
            _ if dice < 0.84 => Idea::Kick,
            _ if dice < 0.92 => Idea::Sit,
            _ => Idea::Bounce,
        };
        if idea == self.last { Idea::Wander } else { idea }
    }

    fn next(&mut self, i: &CompanionInputs, has_legs: bool) {
        let idea = self.idea.take().map(|(idea, _)| idea);
        let is_possible = |idea: &Idea| has_legs || matches!(idea, Idea::Look | Idea::Greet);
        self.chosen = idea.filter(is_possible);
        let idea = match self.chosen {
            Some(idea) => idea,
            None if has_legs => self.think(i),
            None => if self.roll() < 0.4 && self.last != Idea::Bounce { Idea::Bounce } else { Idea::Look },
        };
        // What the duck has refused it does not try again.
        let idea = match idea {
            Idea::Pick if !self.can(SkillRequest::GroundPick) => Idea::Wander,
            Idea::Kick if !self.can(SkillRequest::KickLeft) || !self.can(SkillRequest::KickRight) => Idea::Wander,
            Idea::Sit if !self.can(SkillRequest::SitToggle) => Idea::Wander,
            idea => idea,
        };
        let idea = if idea == Idea::Wander && self.stays { Idea::Bounce } else { idea };
        self.others = if idea == Idea::Pick { 0 } else { self.others.saturating_add(1) };
        self.last = idea;
        let chosen = self.chosen;
        match idea {
            Idea::Look => self.look_around(),
            Idea::Wander => self.set_out(i),
            Idea::Pick => match i.alone.thing.filter(|_| self.may_go(i)) {
                Some(thing) => self.go(thing.at, true),
                None => {
                    // Any spot will do: who knows what lies there.
                    let (far, side) = (self.between([PICK_M, 0.36]), self.between([-0.5, 0.5]));
                    let (sin, cos) = (i.heading + side).sin_cos();
                    self.enter(Stage::Aim([i.place[0] + far * cos, i.place[1] + far * sin, 0.]), 2.2);
                }
            },
            Idea::Kick if i.alone.has_tof && !self.stays && i.ball.is_some_and(|ball| ball.age_s < 2.) => {
                self.wants_ball = true;
                self.enter(Stage::Ball, 1.);
            }
            Idea::Kick => {
                self.side = self.either();
                self.enter(Stage::Kick, 2.4);
            }
            Idea::Sit => {
                let lasts = self.between([6., 10.]);
                self.enter(Stage::Sit, lasts);
            }
            Idea::Greet => self.enter(Stage::Greet, 2.4),
            Idea::Bounce => self.enter(Stage::Bounce, 2.2),
        }
        self.chosen = chosen;
    }

    fn may_go(&self, i: &CompanionInputs) -> bool {
        i.alone.has_tof && !self.stays && self.shuns_s <= 0.
    }

    fn go(&mut self, at: [f32; 3], picks: bool) {
        self.way = Way::default();
        self.enter(Stage::Go(at, picks), GO_S);
    }

    /// To where there is more to see; without a map a few steps this way or that.
    fn set_out(&mut self, i: &CompanionInputs) {
        if let Some(place) = i.alone.frontier.filter(|_| self.may_go(i)) {
            return self.go(place.at, false);
        }
        (self.side, self.turns) = (self.either(), 0);
        self.turn(i);
    }

    /// How far it has strayed, m, and how far to the left the way back is, rad.
    fn home(&self, i: &CompanionInputs) -> (f32, f32) {
        let [x, y] = self.strayed;
        (x.hypot(y), wrap((-y).atan2(-x) - i.heading))
    }

    fn turn(&mut self, i: &CompanionInputs) {
        let (far, bearing) = self.home(i);
        let lasts = if far > HOME_M {
            self.side = 1f32.copysign(bearing);
            (bearing.abs() / i.gait.turn.max(0.1)).clamp(TURN_S[0], TURN_S[1])
        } else {
            self.between(TURN_S)
        };
        self.turns += 1;
        self.enter(Stage::Turn, lasts);
    }

    /// It has turned and looked: now it walks there, if that leads back where it has strayed far.
    fn walk(&mut self, i: &CompanionInputs) {
        let (far, bearing) = self.home(i);
        if far > HOME_M && bearing.abs() > HOME_RAD {
            return if self.turns < TURNS { self.turn(i) } else { self.look_around() };
        }
        (self.way, self.heading) = (Way::default(), i.heading);
        let lasts = self.between(WALK_S);
        self.enter(Stage::Walk, lasts);
    }

    /// One step.
    pub fn step(&mut self, i: &CompanionInputs, seconds: f32) -> Wish {
        self.stage_s += seconds;
        self.shuns_s -= seconds;
        if let Some((_, age)) = &mut self.idea {
            *age += seconds;
        }
        self.idea.take_if(|(_, age)| *age > IDEA_S);
        self.may_play_on(&i.alone);
        self.rest = match () {
            _ if i.in_hand => Some(Rest::InHand),
            _ if i.fallen && (self.rises > RISES || !(i.alone.roams && i.alone.may_rise) && self.lies_s > LIES_S) => Some(Rest::CannotRise),
            _ if i.fallen || i.rising => Some(Rest::Fallen),
            _ => None,
        };
        if self.rest.is_some() {
            if self.stage != Stage::Look {
                self.look_around();
            }
            return Wish::new(Look::To([0.; 4]), Emotion::Neutral);
        }
        let sits = i.alone.sits || self.is_seated;
        let has_legs = i.alone.roams && self.weak.is_none() && (i.balancing || sits) && i.is_safe();
        if !has_legs && !matches!(self.stage, Stage::Look | Stage::Greet | Stage::Bounce) {
            self.look_around();
        }
        if has_legs && sits && !matches!(self.stage, Stage::Sit | Stage::Rise) {
            self.enter(Stage::Rise, 4.);
        }
        let is_over = self.stage_s >= self.lasts_s;
        match self.stage {
            Stage::Look => self.gaze_about(i, has_legs, is_over, seconds),
            Stage::Turn => {
                let mut wish = Wish::new(Look::To(look(0.5 * self.side, 0.2, 0.06 * self.side)), Emotion::Curious);
                if is_over {
                    let lasts = self.between([0.5, 1.1]);
                    self.enter(Stage::Pause, lasts);
                } else {
                    wish.walk[2] = i.gait.turn * self.side;
                }
                wish
            }
            Stage::Pause => {
                if is_over {
                    self.walk(i);
                }
                // At the floor ahead: the depth sensor must see it before the first step.
                Wish::new(Look::To(look(0., 0.3, 0.12 * self.side)), Emotion::Curious)
            }
            Stage::Walk => self.stroll(i, is_over, seconds),
            Stage::Go(at, picks) => self.approach(i, at, picks, is_over, seconds),
            Stage::Aim(at) => self.aim(i, at, is_over),
            Stage::Pick => {
                // The duck may not tell that it is busy.
                if self.stage_s > 3.4 && !i.is_busy || self.stage_s > 8. {
                    self.enter(Stage::Inspect, 3.);
                }
                Wish::new(Look::To([0.; 4]), Emotion::Neutral)
            }
            Stage::Inspect => self.inspect(is_over),
            Stage::Kick => self.kick(i, is_over),
            Stage::Ball => {
                // The engine has taken over, or could not.
                if is_over {
                    self.look_around();
                }
                Wish::new(Look::To([0.; 4]), Emotion::Excited)
            }
            Stage::Sit => {
                let mut wish = self.gaze_about(i, has_legs, false, seconds);
                if !self.has_asked {
                    if !i.is_busy && !sits {
                        wish.skill = Some(SkillRequest::SitToggle);
                    }
                    (self.has_asked, self.is_seated) = (true, true);
                } else if is_over {
                    self.enter(Stage::Rise, 4.);
                }
                wish
            }
            Stage::Rise => {
                let skill = (!self.has_asked).then_some(SkillRequest::SitToggle);
                self.has_asked = true;
                if skill.is_some() {
                    self.is_seated = false;
                } else if is_over {
                    self.look_around();
                }
                Wish { skill, ..Wish::new(Look::To(look(0., -0.1, 0.)), Emotion::Happy) }
            }
            Stage::Bounce => {
                let (part, share) = (self.stage_s, self.stage_s.min(self.lasts_s - self.stage_s).clamp(0., 0.4) / 0.4);
                let wave = |hz: f32| share * (part * hz * TAU).sin();
                let cue = (!std::mem::replace(&mut self.has_asked, true)).then_some(Cue::Quacks);
                if is_over {
                    self.look_around();
                }
                let body = if has_legs { [-0.008 - 0.008 * wave(1.6), 0.05 * wave(0.8), 0.] } else { [0.; 3] };
                Wish { cue, body, sway: [0., 0.1 * wave(1.6), 0., 0.14 * wave(0.8)], beak: 0.5 * wave(1.6).max(0.), ..Wish::new(Look::To([0.; 4]), Emotion::Excited) }
            }
            Stage::Greet => {
                let person = i.person.filter(|person| person.age_s < 3.);
                let is_first = !std::mem::replace(&mut self.has_asked, true);
                let cue = is_first.then_some(if person.is_some() { Cue::Greets } else { Cue::Chirps });
                if is_over {
                    self.look_around();
                }
                let to = person.map_or(Look::To(look(0., -0.3, 0.18)), |person| Look::At(person.at));
                Wish { cue, roll: 0.15, ..Wish::new(to, Emotion::Happy) }
            }
        }
    }

    /// Here and there, for a few seconds.
    fn gaze_about(&mut self, i: &CompanionInputs, has_legs: bool, is_over: bool, seconds: f32) -> Wish {
        let mut cue = None;
        self.gaze_in -= seconds;
        if self.gaze_in <= 0. {
            self.gaze_in = self.between([0.8, 1.5]);
            // Mostly over to the other side, so that it sweeps.
            self.side = if self.roll() < 0.75 { -self.side } else { self.side };
            let (yaw, down, tilt) = (self.between([0.25, 0.8]), self.between([-0.25, 0.3]), self.between([0.04, 0.24]));
            self.gaze = look(yaw * self.side, down, tilt * self.either());
            self.body = [self.between([-0.008, 0.002]), 0., self.between([-0.03, 0.06])];
            cue = (self.roll() < 0.07).then_some(Cue::Chirps);
        }
        if is_over && !i.is_busy {
            self.next(i, has_legs);
        }
        // Now and then the beak wiggles along.
        let beak = if self.gaze[1] < -0.02 && self.gaze_in < 0.5 { 0.2 * (self.gaze_in * 2. * TAU).sin().abs() } else { 0. };
        Wish { cue, beak, body: if has_legs { self.body } else { [0.; 3] }, ..Wish::new(Look::To(self.gaze), self.feel) }
    }

    /// A few steps the way it looks.
    fn stroll(&mut self, i: &CompanionInputs, is_over: bool, seconds: f32) -> Wish {
        let off = wrap(self.heading - i.heading);
        let mut wish = Wish::new(Look::To(look((0.15 * (self.stage_s * 2.).sin() + off).clamp(-0.2, 0.2), 0.3, 0.05 * self.side)), Emotion::Happy);
        if is_over {
            self.look_around();
            return wish;
        }
        // Where something else has turned it, that is its way now.
        if off.abs() > 0.5 {
            self.heading = i.heading;
        }
        match self.way.steer(i, if off.abs() > 0.5 { 0. } else { off }, f32::INFINITY, false, seconds) {
            Ok(walk) => wish.walk = walk,
            Err(why) => self.turn_away(i, why),
        }
        wish
    }

    /// It cannot go on that way.
    fn turn_away(&mut self, i: &CompanionInputs, why: Outcome) {
        if why == Outcome::Blind || self.turns >= TURNS {
            return self.look_around();
        }
        self.side = if i.ground.left_m <= i.ground.right_m { 1. } else { -1. };
        self.turns += 1;
        self.enter(Stage::Turn, TURN_S[1]);
    }

    fn approach(&mut self, i: &CompanionInputs, at: [f32; 3], picks: bool, is_over: bool, seconds: f32) -> Wish {
        let (far, bearing) = i.to(at);
        let mut wish = Wish::new(Look::Walking(at), Emotion::Curious);
        if far <= if picks { PICK_M } else { THERE_M } {
            // This is where it is at home from now on.
            self.strayed = [0.; 2];
            if picks { self.enter(Stage::Aim(at), 2.2) } else { self.look_around() }
            return wish;
        }
        // What it goes to is not in its own way.
        match self.way.steer(i, bearing, if picks { far - 0.08 } else { far }, far < 0.4, seconds) {
            Ok(walk) if !is_over => wish.walk = walk,
            _ => {
                self.shuns_s = SHUNS_S;
                self.look_around();
            }
        }
        wish
    }

    /// Turns to the spot, tilts its head at it, leans down a little, and then picks.
    fn aim(&mut self, i: &CompanionInputs, at: [f32; 3], is_over: bool) -> Wish {
        let (_, bearing) = i.to(at);
        let mut wish = Wish::new(Look::At(at), Emotion::Curious);
        wish.roll = 0.25 * self.side;
        if self.stage_s < 1. && bearing.abs() > 0.3 && !self.stays {
            wish.walk[2] = i.gait.turn.copysign(bearing);
        } else if self.stage_s < 1.7 {
            wish.body = [-0.01, 0., 0.09];
        }
        if !self.has_asked && self.stage_s > 1. {
            self.has_asked = true;
            wish.cue = Some(if self.roll() < 0.5 { Cue::Wonders } else { Cue::Chirps });
        }
        // It stands straight again by then.
        if is_over && i.may_kick() && !i.is_busy {
            wish.skill = Some(SkillRequest::GroundPick);
            self.enter(Stage::Pick, 8.);
        } else if self.stage_s > self.lasts_s + 2. {
            self.look_around();
        }
        wish
    }

    /// What has it got there? A look from this side and from that.
    fn inspect(&mut self, is_over: bool) -> Wish {
        let side = if self.stage_s < 1.3 { self.side } else { -self.side };
        let mut wish = Wish::new(Look::To(look(0.15 * side, 0.35, 0.3 * side)), if self.stage_s < 2. { Emotion::Curious } else { Emotion::Happy });
        wish.beak = if self.stage_s < 1.6 { 0.25 * (self.stage_s * 2.5 * TAU).sin().max(0.) } else { 0. };
        if !self.has_asked && self.stage_s > 2. {
            self.has_asked = true;
            wish.cue = Some(if self.roll() < 0.6 { Cue::Quacks } else { Cue::Chirps });
        }
        if is_over {
            self.look_around();
        }
        wish
    }

    /// A kick at nothing, for the fun of it.
    fn kick(&mut self, i: &CompanionInputs, is_over: bool) -> Wish {
        let mut wish = Wish::new(Look::To(look(0., 0.35, 0.1 * self.side)), Emotion::Excited);
        if !self.has_asked && self.stage_s > 0.9 && i.may_kick() && !i.is_busy {
            self.has_asked = true;
            wish.skill = Some(if self.side > 0. { SkillRequest::KickLeft } else { SkillRequest::KickRight });
        }
        if is_over && !i.is_busy {
            self.look_around();
        }
        wish
    }
}
