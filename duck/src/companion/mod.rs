//! What the duck does by itself, 50 times a second, whatever the model is thinking about: it breathes
//! and glances around, looks at who talks to it, comes over, follows, kicks the ball and dances.
//!
//! [`CompanionEngine::step`] is a plain function of its state and what the duck senses: it waits for
//! nothing, takes no lock and allocates nothing. [`host`] feeds it and does what it says.
//!
//! The operator's stop wins over everything here: while it holds, the output is empty and what was
//! under way is over. In a hand, on its side or leaning too far, the duck stops walking in that step.
pub mod animate;
pub mod gaze;
pub mod host;
pub mod micro_life;
pub mod play_modes;

use crate::audio::Call;
use crate::link::SkillRequest;
use crate::types::{Emotion, EMOTIONS};
use animate::{Alone, Animate, Rest};
use gaze::{aim, clamped, for_body, look, Gaze, Head};
use micro_life::{ease, MicroLife};
use play_modes::{Beat, Game, Look, Play, LOST_S, NEAR_M};

/// One step, s.
pub const STEP_S: f32 = 0.02;
/// The body's pose: height (m), roll and pitch (rad), either way at most, and how fast it changes.
const BODY_LEAST: [f32; 3] = [-0.03, -0.14, -0.12];
const BODY_MOST: [f32; 3] = [0.008, 0.14, 0.12];
const BODY_SPEED: [f32; 3] = [0.14, 0.7, 0.6];
/// The walk changes by this much, m/s² and rad/s².
const WALK_ACCEL: [f32; 3] = [0.8, 0.8, 6.];
/// Leaning further than this, the duck is about to fall: nothing pulls at it then, rad.
const LEAN_MOST: f32 = 0.45;
/// How long it goes on living by itself after the last thing that happened, s.
const LINGERS_S: f32 = 12.;
/// How long it looks towards somebody whom it heard or saw once, s.
const HINT_S: f32 = 5.;
/// Somebody in view is the one who was heard if they are this close to where that was, rad.
const THEIR_RAD: f32 = 0.15;
/// It dozes when nothing has happened for this long, s, and sooner in the dark.
const DOZES_S: f32 = 240.;
const DOZES_DARK_S: f32 = 30.;
/// It leans in to look at what it is shown for this long, s.
const SHOWN_S: f32 = 2.5;
/// The same words are not said again within this time, s.
const REPEAT_S: f32 = 10.;

/// An angle, brought between -π and π.
pub fn wrap(angle: f32) -> f32 {
    angle.sin().atan2(angle.cos())
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CompanionMode {
    #[default]
    IdleAlive,
    Listening,
    Speaking,
    ComeOver,
    FollowMe,
    KickBall,
    ShowAndTell,
    DanceParty,
    /// Let loose by the operator, see [`animate`].
    Animate,
}

impl From<Play> for CompanionMode {
    fn from(play: Play) -> Self {
        match play {
            Play::ComeOver => Self::ComeOver,
            Play::FollowMe => Self::FollowMe,
            Play::KickBall => Self::KickBall,
            Play::Dance => Self::DanceParty,
        }
    }
}

/// How a game ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Done,
    /// By the operator, the model or an emergency stop.
    Stopped,
    NotFound,
    Edge,
    Blocked,
    /// The depth sensor does not see the floor ahead.
    Blind,
    PickedUp,
    Fell,
    Missed,
    GaveUp,
    /// The robot does not take the commands that the game is made of.
    Refused,
    /// It sits on its charger or on a desk: only its head may move.
    Docked,
}

impl Outcome {
    pub fn words(self) -> &'static str {
        match self {
            Self::Done => "done",
            Self::Stopped => "it was stopped",
            Self::NotFound => "nobody and nothing like that was found nearby",
            Self::Edge => "there is an edge ahead; it stopped before it",
            Self::Blocked => "something is in the way",
            Self::Blind => "the depth sensor does not see the floor ahead, so it does not walk",
            Self::PickedUp => "it was picked up",
            Self::Fell => "it fell",
            Self::Missed => "it kicked, and the ball did not move",
            Self::GaveUp => "it did not get there",
            Self::Refused => "the robot refuses the commands that this needs",
            Self::Docked => "it sits on its charger or on a desk, where it moves only its head",
        }
    }
}

/// Something the duck says by itself, without the model.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cue {
    /// The model begins to think about what was said.
    Thinks,
    Coming,
    Greets,
    Follows,
    LostYou,
    NotFound,
    SeesBall,
    Goal,
    Missed,
    Edge,
    Blocked,
    Dances,
    PickedUp,
    Recovered,
    /// Sounds without words.
    Chirps,
    Quacks,
    /// Before it picks something up.
    Wonders,
}

impl Cue {
    fn of(why: Outcome) -> Option<Self> {
        match why {
            Outcome::Edge => Some(Self::Edge),
            Outcome::Blocked | Outcome::Blind => Some(Self::Blocked),
            Outcome::Missed => Some(Self::Missed),
            _ => None,
        }
    }

    /// The words, if any, and the sound that goes ahead of them.
    pub fn words(self) -> (&'static str, Call) {
        match self {
            Self::Thinks => ("", Call::Chirp),
            Self::Coming => ("I'm coming!", Call::Chirp),
            Self::Greets => ("Hi! Here I am!", Call::Trill),
            Self::Follows => ("Yay! I'm right behind you!", Call::Trill),
            Self::LostYou => ("Hey, where did you go?", Call::Chirp),
            Self::NotFound => ("Hmm, I can't find it anywhere.", Call::Chirp),
            Self::SeesBall => ("Ooh, I see the ball!", Call::Trill),
            Self::Goal => ("Goal! Did you see that?", Call::Trill),
            Self::Missed => ("Oops, I missed it!", Call::Squawk),
            Self::Edge => ("Whoa, that's an edge! I'm staying here.", Call::Squawk),
            Self::Blocked => ("I can't get through here.", Call::Chirp),
            Self::Dances => ("Dance party!", Call::Trill),
            Self::PickedUp => ("Whee! I'm flying!", Call::Trill),
            Self::Recovered => ("Oopsie! I'm okay!", Call::Quack),
            Self::Chirps => ("", Call::Chirp),
            Self::Quacks => ("", Call::Quack),
            Self::Wonders => ("Ooh, what's this?", Call::Chirp),
        }
    }
}

/// Where a person's head or the ball was seen last, in the room, m, and how long ago, s.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sighting {
    pub at: [f32; 3],
    pub age_s: f32,
}

impl Sighting {
    /// It names a place, and not one that a comparison lets slip through.
    fn is_sound(&self) -> bool {
        self.at.iter().all(|v| v.is_finite()) && self.age_s >= 0.
    }
}

/// What the depth sensor says of the floor around, in m.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ground {
    /// To what stands in the way; infinite where nothing does.
    pub ahead_m: f32,
    /// How far that reaches to either side.
    pub left_m: f32,
    pub right_m: f32,
    /// The floor ends close ahead.
    pub edge: bool,
    /// The floor ahead is seen.
    pub floor: bool,
}

impl Default for Ground {
    /// Nothing is seen, so nothing is safe to walk on.
    fn default() -> Self {
        Self { ahead_m: f32::INFINITY, left_m: 0., right_m: 0., edge: false, floor: false }
    }
}

impl Ground {
    /// There is floor ahead, and room on it.
    pub fn is_clear(&self) -> bool {
        self.floor && !self.edge && self.ahead_m >= NEAR_M
    }
}

/// The speeds that suit the body: m/s forward, and rad/s turning on the spot. None is ever exceeded.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Gait {
    pub cruise: f32,
    pub slow: f32,
    pub turn: f32,
}

/// The duck and what it senses at one moment. Places are in the room's frame, in m.
#[derive(Clone, Copy, Debug)]
pub struct CompanionInputs {
    /// The operator's emergency stop holds, or was asked for.
    pub e_stop: bool,
    pub in_hand: bool,
    pub fallen: bool,
    /// Its legs try to get up just now; it can be asked to.
    pub rising: bool,
    pub can_rise: bool,
    pub balancing: bool,
    /// A skill is under way.
    pub is_busy: bool,
    /// It says itself that it walks: during a skill, or sitting, it is told to and does not.
    pub is_walking: bool,
    pub lean_rad: f32,
    pub place: [f32; 2],
    pub heading: f32,
    /// How the body is turned, w first, and where the head sits on it.
    pub torso: [f32; 4],
    pub head_at: [f32; 3],
    /// Left and right: from the body's middle forward to the toe, and left to the foot's middle.
    pub feet: [[f32; 2]; 2],
    pub is_stock_body: bool,
    pub gait: Gait,
    pub person: Option<Sighting>,
    pub ball: Option<Sighting>,
    pub ground: Ground,
    pub listening: bool,
    pub thinking: bool,
    /// The large model thinks, which takes longer.
    pub ponders: bool,
    /// Somebody is heard or seen there, whom nothing follows yet.
    pub hint: Option<Sighting>,
    /// It may move nothing but its head and its beak.
    pub docked: bool,
    pub dark: bool,
    /// How loud its own speech is now, 0 to 1; `None` while it is silent.
    pub speech: Option<f32>,
    /// A picture is being taken for the model: something is shown to it.
    pub shown: bool,
    /// The music, from whatever hears it.
    pub beat: Option<Beat>,
    pub alone: Alone,
}

impl CompanionInputs {
    /// How far away a place is, m, and how far to the left, rad.
    pub fn to(&self, at: [f32; 3]) -> (f32, f32) {
        let (x, y) = (at[0] - self.place[0], at[1] - self.place[1]);
        (x.hypot(y), wrap(y.atan2(x) - self.heading))
    }

    /// Nothing pulls at a duck that is carried, lies, or is about to.
    fn is_safe(&self) -> bool {
        !self.in_hand && !self.fallen && self.lean_rad <= LEAN_MOST
    }

    /// The duck stands well enough on one foot, with nothing before the other but the ball.
    pub fn may_kick(&self) -> bool {
        !self.e_stop && self.is_safe() && self.balancing && self.ground.is_clear()
    }

    /// Without what cannot be: a sighting that is no place, or any while the duck's own is unknown.
    fn sound(&self) -> Self {
        let is_placed = self.heading.is_finite() && self.place.iter().all(|v| v.is_finite());
        let sound = |sighting: Option<Sighting>| sighting.filter(|sighting| is_placed && sighting.is_sound());
        let alone = Alone { frontier: sound(self.alone.frontier), thing: sound(self.alone.thing), ..self.alone };
        Self { person: sound(self.person), ball: sound(self.ball), hint: sound(self.hint), alone, ..*self }
    }
}

/// What the duck is to do now.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CompanionOutput {
    /// The head, the body and the beak are to be moved. Without it nothing here may be sent.
    pub moves: bool,
    pub mode: CompanionMode,
    /// Neck, pitch, yaw, roll as this body takes them, rad.
    pub head: Head,
    /// Height (m), roll, pitch (rad).
    pub body: [f32; 3],
    /// Forward, left (m/s), turning left (rad/s).
    pub walk: [f32; 3],
    /// 0 closed to 1 open.
    pub beak: f32,
    pub feelings: [f32; EMOTIONS],
    /// While dancing; `None` gives the lamp back.
    pub lamp: Option<[u8; 3]>,
    pub skill: Option<SkillRequest>,
    pub cue: Option<Cue>,
    pub ended: Option<(Play, Outcome)>,
}
const _: () = assert!(size_of::<CompanionOutput>() <= 128 && !std::mem::needs_drop::<CompanionOutput>());

impl CompanionOutput {
    const STILL: Self = Self {
        moves: false, mode: CompanionMode::IdleAlive, head: [0.; 4], body: [0.; 3], walk: [0.; 3], beak: 0., feelings: [0.; EMOTIONS],
        lamp: None, skill: None, cue: None, ended: None,
    };
}

#[derive(Clone, Copy, Debug)]
pub struct CompanionEngine {
    /// It lives on without anything happening, not only for a while after.
    pub never_rests: bool,
    awake: bool,
    calm_s: f32,
    life: MicroLife,
    gaze: Gaze,
    game: Option<Game>,
    /// Asked for by name: the pose it comes back to.
    held_head: Option<Head>,
    body_rest: [f32; 3],
    /// What was put out last, in the drawn duck's angles.
    head: Gaze,
    body: [f32; 3],
    walk: [f32; 3],
    beak: f32,
    shown_s: f32,
    was_thinking: bool,
    /// How closely it looks at something: feelings move the head less then.
    lock: f32,
    /// The ball where it lay still, and how long it is looked after now that it rolled.
    ball_lay: Option<[f32; 3]>,
    ball_rolls_s: f32,
    said: Option<(Cue, f32)>,
    /// The operator has let it loose: this is what it is up to.
    animate: Option<Animate>,
}
const _: () = assert!(size_of::<CompanionEngine>() <= 768 && !std::mem::needs_drop::<CompanionEngine>());

impl Default for CompanionEngine {
    fn default() -> Self {
        Self {
            never_rests: false, awake: false, calm_s: 0., life: MicroLife::default(), gaze: Gaze::default(), game: None, held_head: None, body_rest: [0.; 3],
            head: Gaze::default(), body: [0.; 3], walk: [0.; 3], beak: 0., shown_s: 0., was_thinking: false, lock: 0., ball_lay: None, ball_rolls_s: 0., said: None, animate: None,
        }
    }
}

impl CompanionEngine {
    pub fn is_awake(&self) -> bool {
        self.awake
    }

    /// Begins to move from the pose that the head is in, as the body tells it.
    pub fn wake(&mut self, head: Head, is_stock_body: bool) {
        if !self.awake {
            (self.awake, self.calm_s) = (true, 0.);
            self.resume_head(head, is_stock_body);
        }
    }

    /// Goes on from the pose that somebody else has left the head in, as the body tells it.
    pub fn resume_head(&mut self, head: Head, is_stock_body: bool) {
        // Turning the signs twice gives them back.
        let head = Gaze::from(for_body(head, is_stock_body));
        (self.gaze, self.head) = (head, head);
    }

    /// Lets go of the duck in that moment; the next [`Self::wake`] begins anew.
    pub fn sleep(&mut self) -> Option<(Play, Outcome)> {
        let ended = self.stop(Outcome::Stopped);
        *self = Self { never_rests: self.never_rests, ..Self::default() };
        ended
    }

    pub fn playing(&self) -> Option<Play> {
        self.game.map(|game| game.play)
    }

    /// Begins a game; one under way is over.
    pub fn play(&mut self, play: Play) -> Option<(Play, Outcome)> {
        let ended = self.stop(Outcome::Stopped);
        (self.game, self.held_head, self.calm_s) = (Some(Game::new(play)), None, 0.);
        ended
    }

    /// Lets it loose until it sleeps, or takes that back. `seed`: another one for another life.
    pub fn animate(&mut self, seed: Option<u32>) {
        if self.plays_alone() {
            self.stop(Outcome::Stopped);
        }
        (self.animate, self.held_head) = (seed.map(Animate::new), None);
    }

    pub fn animated(&self) -> Option<&Animate> {
        self.animate.as_ref()
    }

    pub fn animated_mut(&mut self) -> Option<&mut Animate> {
        self.animate.as_mut()
    }

    /// The game under way is its own idea.
    pub fn plays_alone(&self) -> bool {
        self.game.is_some() && self.animate.is_some_and(|animate| animate.plays_ball)
    }

    pub fn stop(&mut self, why: Outcome) -> Option<(Play, Outcome)> {
        let game = self.game.take()?;
        self.animate.iter_mut().for_each(Animate::end_ball);
        Some((game.play, why))
    }

    /// The model or the operator put the head there, as this body takes it: it stays until something else is
    /// worth a look.
    pub fn hold_head(&mut self, head: Head, is_stock_body: bool) {
        self.held_head = Some(clamped(for_body(head, is_stock_body)));
    }

    pub fn hold_body(&mut self, body: [f32; 3]) {
        self.body_rest = body;
    }

    /// Whoever talks, a ball that rolls, or a person near: something to look at without a game.
    fn worth_a_look(&mut self, i: &CompanionInputs, attends: bool, seconds: f32) -> Option<[f32; 3]> {
        let seen = |sighting: Option<Sighting>| sighting.filter(|s| s.age_s < LOST_S).map(|s| s.at);
        self.ball_rolls_s -= seconds;
        if let Some(ball) = seen(i.ball) {
            let lay = self.ball_lay.get_or_insert(ball);
            if (ball[0] - lay[0]).hypot(ball[1] - lay[1]) > 0.04 {
                (*lay, self.ball_rolls_s) = (ball, 1.2);
            }
        }
        match (seen(i.person), seen(i.ball)) {
            (_, Some(ball)) if self.ball_rolls_s > 0. && !attends => Some(ball),
            (person, _) => {
                let Some(hint) = i.hint.filter(|hint| hint.age_s < HINT_S) else { return person };
                // Whoever is in view may not be the one who calls, however close they sit: only right there is it them.
                let is_them = i.person.is_some_and(|seen| seen.age_s < 1. && wrap(i.to(seen.at).1 - i.to(hint.at).1).abs() < THEIR_RAD);
                if is_them { person } else { Some(hint.at) }
            }
        }
    }

    /// One step of [`STEP_S`], or as long as was given.
    pub fn step(&mut self, seconds: f32, i: &CompanionInputs) -> CompanionOutput {
        if i.e_stop {
            return CompanionOutput { ended: self.sleep(), ..CompanionOutput::STILL };
        }
        if !self.awake {
            return CompanionOutput::STILL;
        }
        let seconds = if seconds.is_finite() { seconds.clamp(0., 0.1) } else { 0. };
        if self.plays_alone() && self.animate.as_mut().is_some_and(|animate| !animate.may_play_on(&i.alone)) {
            self.stop(Outcome::Stopped);
        }
        let mut sound = i.sound();
        let is_wanted = i.listening || i.thinking || i.shown || self.shown_s > seconds;
        let attends = is_wanted || i.speech.is_some();
        // Its own voice, and be it a chirp, keeps one that is let loose from nothing.
        let is_alone = self.animate.is_some() && self.game.is_none() && !is_wanted && !i.alone.is_taken;
        if is_alone && !i.alone.has_tof {
            // Nothing tells it of the floor: it takes a few steps at a time, see [`animate`].
            sound.ground = Ground { floor: true, ..Ground::default() };
        }
        let i = &sound;
        let reaction = self.life.react(i, seconds);
        let (mut cue, mut skill) = (reaction.cue, reaction.skill);
        if let Some(animate) = &mut self.animate {
            // It tries more than once, and only where it may use its legs.
            skill = animate.rise(i, seconds);
            if !is_alone {
                animate.pause(if i.alone.is_taken { Some(Rest::Waits) } else { None });
            }
        }
        let is_safe = i.is_safe();
        let mut ended = match (i.in_hand, i.fallen) {
            (true, _) => self.stop(Outcome::PickedUp),
            (_, true) => self.stop(Outcome::Fell),
            _ => None,
        };

        self.shown_s = if i.shown { SHOWN_S } else { self.shown_s - seconds };
        let is_shown = self.shown_s > 0.;
        if i.thinking && !self.was_thinking {
            cue = cue.or(Some(Cue::Thinks));
        }
        self.was_thinking = i.thinking;
        if attends || self.game.is_some() || self.life.is_stirred() {
            self.calm_s = 0.;
        }
        if attends {
            self.held_head = None;
        }
        self.calm_s += seconds;
        let rests = self.calm_s > LINGERS_S && !self.never_rests;
        // Nothing happened for long, or the light is out. In active idle modes it stays lively while the room is lit.
        let is_drowsy = self.calm_s > if i.dark { DOZES_DARK_S } else { DOZES_S } && (i.dark || !self.never_rests);

        // Where to look, how it feels, and what a game wants.
        let sight = self.worth_a_look(i, attends, seconds);
        let mut wish = match (&mut self.game, &mut self.animate) {
            (Some(game), _) => Some(game.step(i, seconds)),
            (None, Some(animate)) if is_alone => Some(animate.step(i, seconds)),
            _ => None,
        };
        let mode = match &self.game {
            Some(game) => game.play.into(),
            _ if is_shown => CompanionMode::ShowAndTell,
            _ if is_alone => CompanionMode::Animate,
            _ if i.speech.is_some() => CompanionMode::Speaking,
            _ if attends => CompanionMode::Listening,
            _ => CompanionMode::IdleAlive,
        };
        if let Some(wish) = &mut wish {
            (cue, skill) = (cue.or(wish.cue), skill.or(wish.skill));
            if let Some(why) = wish.ended {
                ended = self.stop(why);
                wish.walk = [0.; 3];
            }
        }
        let at = |at: [f32; 3], roll: f32| aim(i.torso, i.head_at, at, roll, i.is_stock_body);
        let (target, feel) = match (&wish, mode) {
            (Some(wish), _) => (match wish.look {
                Look::To(head) => head,
                Look::At(place) => at(place, wish.roll).unwrap_or_default(),
                Look::Walking(place) => {
                    let [neck, pitch, yaw, _] = at(place, 0.).unwrap_or_default();
                    look(yaw.clamp(-0.2, 0.2), (neck + pitch).clamp(0.24, 1.), 0.)
                }
            }, wish.feel),
            (_, CompanionMode::Listening) if i.ponders => (look(0.3, -0.5, 0.3), Emotion::Curious),
            // Closer to what is held up, with a tilt.
            (_, CompanionMode::ShowAndTell) => (sight.and_then(|place| at(place, 0.2)).unwrap_or(look(0., -0.1, 0.2)), Emotion::Curious),
            // People are above it.
            (_, CompanionMode::Listening) => (sight.and_then(|place| at(place, 0.2)).unwrap_or(look(0., -0.3, 0.2)), Emotion::Curious),
            (_, CompanionMode::Speaking) => (sight.and_then(|place| at(place, 0.)).unwrap_or(look(0., -0.25, 0.)), Emotion::Happy),
            _ if rests || self.held_head.is_some() => (self.held_head.unwrap_or_default(), Emotion::Neutral),
            _ if i.fallen => ([0.; 4], Emotion::Sleepy),
            _ if self.life.is_stirred() => ([0.; 4], Emotion::Happy),
            _ if is_drowsy && sight.is_none() => (look(0., 0.45, 0.08), Emotion::Sleepy),
            _ => (sight.and_then(|place| at(place, 0.05)).unwrap_or_else(|| self.life.glance(seconds)), Emotion::Neutral),
        };
        let looks_at_something = wish.is_some() || attends || sight.is_some();
        ease(&mut self.lock, looks_at_something, seconds);

        // All that moves the head, laid over each other.
        let gesture = self.life.feel(feel, seconds);
        let share = if rests || !is_safe && !i.in_hand { 0. } else { 1. - 0.75 * self.lock };
        let base = self.gaze.step(if is_safe { target } else { [0.; 4] }, seconds);
        let speech = i.speech.filter(|level| level.is_finite()).map_or(0., |level| level.clamp(0., 1.));
        let (sway, wiggle) = (wish.filter(|_| is_safe).map_or([0.; 4], |wish| wish.sway), self.life.wiggle());
        let moods = [gesture.neck, gesture.pitch - 0.1 * speech, gesture.yaw, gesture.roll];
        // The sum is what the neck feels, so that is what is kept smooth.
        self.head.chase(std::array::from_fn(|k| base[k] + share * moods[k] + sway[k] + wiggle[k]), seconds);

        let breath = self.life.breathe(is_safe && !rests && self.walk == [0.; 3], seconds);
        let lean_in = if is_shown && self.game.is_none() { 0.07 } else { 0. };
        for k in 0..3 {
            let posed = self.body_rest[k] + breath[k] + wish.map_or(0., |wish| wish.body[k]) + if k == 2 { lean_in } else { 0. };
            let posed = if is_safe && !i.docked { posed.clamp(BODY_LEAST[k], BODY_MOST[k]) } else { 0. };
            self.body[k] += (posed - self.body[k]).clamp(-BODY_SPEED[k] * seconds, BODY_SPEED[k] * seconds);
        }

        let wanted = wish.map_or([0.; 3], |wish| wish.walk);
        if i.docked {
            skill = None;
        }
        if !is_safe || i.docked || !i.balancing || wanted == [0.; 3] || !wanted.iter().all(|v| v.is_finite()) || i.ground.edge && self.walk[0] > 0. {
            // Not by and by: the duck keeps its balance by itself.
            self.walk = [0.; 3];
        } else {
            let most = [i.gait.cruise, 0., i.gait.turn];
            if is_alone {
                // The policies do not begin to walk below these.
                let turns_only = wanted[0] == 0.;
                for (k, least) in [(0, i.gait.slow), (2, if turns_only { i.gait.turn } else { 0. })] {
                    let least = least.min(wanted[k].abs());
                    if self.walk[k] * wanted[k].signum() < least {
                        self.walk[k] = least.copysign(wanted[k]);
                    }
                }
            }
            for k in 0..3 {
                let speed = WALK_ACCEL[k] * seconds;
                self.walk[k] = (self.walk[k] + (wanted[k] - self.walk[k]).clamp(-speed, speed)).clamp(-most[k], most[k]);
            }
            // Slowing down by and by would carry it on towards what it must not reach.
            if !i.ground.is_clear() {
                self.walk[0] = self.walk[0].min(0.);
            }
            // Nor backwards, where it sees nothing.
            if wanted[0] >= 0. {
                self.walk[0] = self.walk[0].max(0.);
            }
        }
        if let (Some(animate), true) = (&mut self.animate, is_alone) {
            animate.went(self.walk[0], i.heading, seconds);
            if std::mem::take(&mut animate.wants_ball) {
                animate.plays_ball = true;
                self.game = Some(Game::new(Play::KickBall));
            }
        } else if let Some(game) = &mut self.game {
            game.went(if i.is_walking && !i.is_busy { self.walk[0] } else { 0. }, i.heading, seconds);
        }

        // The beak opens fast and closes softly, with the syllables.
        let mumbles = if self.never_rests && !attends && wish.is_none() && !is_drowsy { self.life.mumble(seconds) } else { 0. };
        let open = speech.max(mumbles).max(share * gesture.beak).max(wish.map_or(0., |wish| wish.beak));
        self.beak += (open - self.beak) * (1. - (-seconds / if open > self.beak { 0.02 } else { 0.06 }).exp());

        if let Some((_, ago)) = &mut self.said {
            *ago += seconds;
        }
        cue = cue.filter(|cue| *cue == Cue::Thinks || self.said.is_none_or(|(said, ago)| said != *cue || ago > REPEAT_S));
        if let Some(cue) = cue.filter(|cue| *cue != Cue::Thinks) {
            self.said = Some((cue, 0.));
        }
        if rests && self.calm_s > LINGERS_S + 2. {
            self.awake = false;
        }
        CompanionOutput {
            moves: true, mode, head: for_body(self.head.at, i.is_stock_body), body: self.body, walk: self.walk, beak: self.beak.clamp(0., 1.),
            feelings: self.life.feelings(), lamp: wish.filter(|wish| wish.ended.is_none()).and_then(|wish| wish.lamp), skill, cue, ended,
        }
    }
}

#[cfg(test)]
mod tests;
