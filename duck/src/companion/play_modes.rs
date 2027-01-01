//! The games: coming over, following, kicking the ball and dancing. Each is a small state machine that
//! says every step where to walk and look.
//!
//! It walks only over floor that the depth sensor sees, never over an edge, and around what stands in
//! its way. A game always ends, and says how.
use super::gaze::{look, Head};
use super::{wrap, CompanionInputs, Cue, Ground, Outcome, Sighting};
use crate::link::SkillRequest;
use crate::types::Emotion;
use std::f32::consts::{PI, TAU};

/// How far from a person it stops when it comes over, and how far behind one it follows, m.
pub const COME_M: f32 = 0.65;
pub const FOLLOW_M: f32 = 0.75;
/// It walks after them again from here on: a person who shifts their weight is not walking.
const FOLLOW_AGAIN_M: f32 = 0.88;
/// Not seen for this long, a target is looked for.
pub const LOST_S: f32 = 0.8;
/// On its way it goes on for this long to where they were last: around a corner they are easily out of view.
const TRUSTS_S: f32 = 3.;
/// One look around, and how long it searches in all, s.
const PAN_S: f32 = 3.6;
const SEARCH_S: f32 = 24.;
/// A game that gets nowhere ends after this, s. Following and dancing are not among those.
const GIVES_UP_S: f32 = 75.;
/// Something this near is walked around, or turned away from on the spot, m.
const AVOID_M: f32 = 0.36;
pub const NEAR_M: f32 = 0.2;
pub const BALL_RADIUS_M: f32 = 0.021;
/// The ball lies right for a kick: the most between toe and ball, and off the foot's middle, m.
const KICK_GAP_M: f32 = 0.03;
const KICK_OFF_M: f32 = 0.018;
/// It has no eyes behind: at most this far back, over floor that it has just walked, m.
const BACK_MOST_M: f32 = 0.08;
/// Turned further than this from the way it came, rad, the floor behind it is another.
const BACK_TURN: f32 = 0.3;
/// It waits this long for a safe moment to kick, s.
const KICK_WAITS_S: f32 = 3.;
/// A ball that moved this far was hit, m.
const HIT_M: f32 = 0.06;
const KICKS: u8 = 3;
/// A ball at its toes is under what the camera sees, however low the head: within this distance (m) the
/// duck goes by where it saw it last, for so long (s).
const TOES_M: f32 = 0.28;
const TOES_S: f32 = 8.;
const DANCE_S: f32 = 30.;
/// Its own beat, with no music to hear.
const OWN_BPM: f32 = 112.;
/// Faster music gets every other beat: the neck could not follow, and the lamp must stay under three
/// flashes a second. Music near the limit stays with what it had.
const HALVES_BPM: [f32; 2] = [150., 170.];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Play {
    ComeOver,
    FollowMe,
    KickBall,
    Dance,
}

impl Play {
    pub fn name(self) -> &'static str {
        match self {
            Self::ComeOver => "come over",
            Self::FollowMe => "follow me",
            Self::KickBall => "kick the ball",
            Self::Dance => "dance party",
        }
    }

    /// It comes to an end without being told.
    pub fn ends_soon(self) -> bool {
        matches!(self, Self::ComeOver | Self::KickBall)
    }
}

/// The music's beat at this moment.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Beat {
    pub bpm: f32,
    /// How far the current beat is, 0 to 1.
    pub phase: f32,
}

/// Where a game wants the head.
#[derive(Clone, Copy, Debug)]
pub enum Look {
    At([f32; 3]),
    /// Towards it, but low enough to see the floor ahead.
    Walking([f32; 3]),
    To(Head),
}

/// What a game asks for in one step.
#[derive(Clone, Copy, Debug)]
pub struct Wish {
    pub walk: [f32; 3],
    pub look: Look,
    pub roll: f32,
    pub feel: Emotion,
    pub cue: Option<Cue>,
    pub skill: Option<SkillRequest>,
    pub lamp: Option<[u8; 3]>,
    /// Laid over the head's and the body's pose, and the beak.
    pub sway: Head,
    pub body: [f32; 3],
    pub beak: f32,
    pub ended: Option<Outcome>,
}

impl Wish {
    pub fn new(look: Look, feel: Emotion) -> Self {
        Self { walk: [0.; 3], look, roll: 0., feel, cue: None, skill: None, lamp: None, sway: [0.; 4], body: [0.; 3], beak: 0., ended: None }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Phase {
    Search,
    Go,
    /// With the person: greeting them, or waiting until they walk on.
    With,
    /// Before the kick, standing still.
    Settle,
    Watch,
    Cheer,
}

/// The way towards something, around what stands in it.
#[derive(Clone, Copy, Debug)]
pub struct Way {
    /// 1 to the left, -1 to the right: which way it searches, and goes around something.
    pub side: f32,
    turns: bool,
    /// Still to walk straight on beside what it goes around, m.
    detour_m: f32,
    edge_s: f32,
    blind_s: f32,
    blocked_s: f32,
}

impl Default for Way {
    fn default() -> Self {
        Self { side: 1., turns: false, detour_m: 0., edge_s: 0., blind_s: 0., blocked_s: 0. }
    }
}

impl Way {
    /// The speeds towards something `far` away, `bearing` to the left.
    pub fn steer(&mut self, i: &CompanionInputs, bearing: f32, far: f32, slowly: bool, seconds: f32) -> Result<[f32; 3], Outcome> {
        let Ground { ahead_m, left_m, right_m, edge, floor } = i.ground;
        self.edge_s = if edge { self.edge_s + seconds } else { 0. };
        if edge {
            return if self.edge_s > 0.15 { Err(Outcome::Edge) } else { Ok([0.; 3]) };
        }
        let speed = if slowly { i.gait.slow } else { i.gait.cruise };
        // What stands behind the target is not in the way.
        let in_way = ahead_m < AVOID_M.min(far);
        if in_way && self.detour_m <= 0. {
            self.side = if left_m <= right_m { 1. } else { -1. };
        }
        self.turns = bearing.abs() > if self.turns { 0.2 } else { 0.6 };
        let mut walk = if in_way {
            self.detour_m = 0.22;
            [if ahead_m < NEAR_M { 0. } else { i.gait.slow }, 0., i.gait.turn * self.side]
        } else if self.detour_m > 0. {
            self.detour_m -= i.gait.cruise * seconds;
            [i.gait.cruise, 0., 0.]
        } else if self.turns {
            [0., 0., i.gait.turn.copysign(bearing)]
        } else {
            [speed, 0., (2.5 * bearing).clamp(-i.gait.turn, i.gait.turn)]
        };
        self.blocked_s = if in_way { self.blocked_s + seconds } else { (self.blocked_s - seconds / 2.).max(0.) };
        let blind = walk[0] > 0. && !floor;
        self.blind_s = if blind { self.blind_s + seconds } else { 0. };
        if blind {
            walk[0] = 0.;
        }
        match () {
            _ if self.blocked_s > 8. => Err(Outcome::Blocked),
            _ if self.blind_s > 3. => Err(Outcome::Blind),
            _ => Ok(walk),
        }
    }
}

/// A game under way.
#[derive(Clone, Copy, Debug)]
pub struct Game {
    pub play: Play,
    phase: Phase,
    /// In this phase, and in all, s.
    phase_s: f32,
    all_s: f32,
    search_s: f32,
    /// Where it looked when it began to turn on, while searching.
    turn_from: f32,
    way: Way,
    /// How far back the floor is known, m, and which way it was heading over it.
    back_m: f32,
    back_heading: f32,
    has_seen: bool,
    foot: usize,
    kicks: u8,
    ball_was: [f32; 2],
    dance: Dance,
}

impl Game {
    pub fn new(play: Play) -> Self {
        Self {
            play, phase: Phase::Search, phase_s: 0., all_s: 0., search_s: 0., turn_from: 0., way: Way::default(),
            back_m: 0., back_heading: 0., has_seen: false, foot: 0, kicks: 0, ball_was: [0.; 2], dance: Dance::default(),
        }
    }

    fn enter(&mut self, phase: Phase) {
        (self.phase, self.phase_s) = (phase, 0.);
        if phase == Phase::Search {
            self.search_s = 0.;
        }
    }

    pub fn step(&mut self, i: &CompanionInputs, seconds: f32) -> Wish {
        (self.phase_s, self.all_s) = (self.phase_s + seconds, self.all_s + seconds);
        if wrap(i.heading - self.back_heading).abs() > BACK_TURN {
            self.back_m = 0.;
        }
        let mut wish = match self.play {
            Play::ComeOver | Play::FollowMe => self.join(i, seconds),
            Play::KickBall => self.kick(i, seconds),
            Play::Dance => self.dance.step(i.beat, seconds),
        };
        if wish.ended.is_none() && self.play.ends_soon() && self.all_s > GIVES_UP_S {
            wish.ended = Some(Outcome::GaveUp);
        }
        wish
    }

    /// The duck walks forward so fast, after all that held it back: that floor is known.
    pub fn went(&mut self, forward: f32, heading: f32, seconds: f32) {
        let ahead = forward.max(0.) * seconds;
        if ahead > 0. {
            self.back_m = (self.back_m + ahead).min(BACK_MOST_M);
            // The mean over that floor, so that a bend on the way there counts by its share.
            self.back_heading += wrap(heading - self.back_heading) * (ahead / self.back_m).min(1.);
        }
    }

    /// Looks around, then turns on the spot and looks around again.
    fn search(&mut self, i: &CompanionInputs, down: f32, seconds: f32) -> Wish {
        self.search_s += seconds;
        let pans = self.phase_s < PAN_S;
        let yaw = if pans { 0.8 * self.way.side * (self.phase_s / PAN_S * TAU).sin() } else { 0. };
        let mut wish = Wish::new(Look::To(look(yaw, down, 0.)), Emotion::Curious);
        if self.search_s > SEARCH_S {
            (wish.ended, wish.cue) = (Some(Outcome::NotFound), Some(Cue::NotFound));
        } else if pans {
            self.turn_from = i.heading;
        } else if wrap(i.heading - self.turn_from).abs() < 1.3 && self.phase_s < PAN_S + 4. && !i.ground.edge {
            wish.walk[2] = i.gait.turn * self.way.side;
        } else {
            self.phase_s = 0.;
        }
        wish
    }

    /// To a person, and with [`Play::FollowMe`] after them.
    fn join(&mut self, i: &CompanionInputs, seconds: f32) -> Wish {
        let follows = self.play == Play::FollowMe;
        let Some(Sighting { at, .. }) = i.person.filter(|person| person.age_s < if self.phase == Phase::Go { TRUSTS_S } else { LOST_S }) else {
            let mut cue = None;
            if self.phase != Phase::Search {
                if let Some(person) = i.person {
                    self.way.side = 1f32.copysign(i.to(person.at).1);
                }
                self.enter(Phase::Search);
                cue = Some(Cue::LostYou);
            }
            let mut wish = self.search(i, -0.2, seconds);
            wish.cue = wish.cue.or(cue);
            return wish;
        };
        let (far, bearing) = i.to(at);
        let mut wish = Wish::new(Look::At(at), Emotion::Happy);
        if self.phase == Phase::Search {
            self.enter(Phase::Go);
            if !self.has_seen {
                wish.cue = Some(if follows { Cue::Follows } else { Cue::Coming });
            }
            self.has_seen = true;
        }
        let near = if follows { FOLLOW_M } else { COME_M };
        if self.phase == Phase::Go {
            if far <= near {
                self.enter(Phase::With);
                wish.cue = wish.cue.or((!follows).then_some(Cue::Greets));
            } else {
                wish.feel = Emotion::Excited;
                match self.way.steer(i, bearing, far, false, seconds) {
                    Ok(walk) => wish.walk = walk,
                    Err(why) => (wish.ended, wish.cue) = (Some(why), Cue::of(why)),
                }
                if wish.walk[0] > 0. || !i.ground.floor {
                    wish.look = Look::Walking(at);
                }
                return wish;
            }
        }
        // With them: up at their face, and the body after the head.
        self.way.turns = bearing.abs() > if self.way.turns { 0.2 } else { 0.5 };
        if self.way.turns && !i.ground.edge {
            wish.walk[2] = i.gait.turn.copysign(bearing);
        }
        wish.roll = 0.12 * self.way.side;
        if follows && far > FOLLOW_AGAIN_M {
            self.enter(Phase::Go);
        } else if !follows && self.phase_s > 2. && !self.way.turns {
            wish.ended = Some(Outcome::Done);
        }
        wish
    }

    /// To the ball with the foot that is nearer to it.
    fn kick(&mut self, i: &CompanionInputs, seconds: f32) -> Wish {
        let watches = matches!(self.phase, Phase::Watch | Phase::Cheer);
        let Some(Sighting { at, .. }) = i.ball.filter(|ball| ball.age_s < if watches { f32::INFINITY } else if self.has_seen && i.to(ball.at).0 < TOES_M { TOES_S } else { LOST_S }) else {
            if self.phase != Phase::Search {
                self.enter(Phase::Search);
            }
            return self.search(i, 0.45, seconds);
        };
        let mut wish = Wish::new(Look::At(at), Emotion::Excited);
        let (far, bearing) = i.to(at);
        let (ahead, left) = (far * bearing.cos(), far * bearing.sin());
        if ahead > 0.3 {
            self.foot = usize::from(left < 0.);
        }
        let [toe, middle] = i.feet[self.foot];
        // To the ball's near side, and from the foot's middle to the ball's.
        let (gap, off) = (ahead - toe - BALL_RADIUS_M, left - middle);
        if !gap.is_finite() || !off.is_finite() {
            // Where its feet are is not known.
            return wish;
        }
        match self.phase {
            Phase::Search | Phase::With => {
                self.enter(Phase::Go);
                wish.cue = (!self.has_seen).then_some(Cue::SeesBall);
                self.has_seen = true;
            }
            Phase::Go if gap <= KICK_GAP_M => {
                if gap < -0.03 {
                    // Beside the foot or under it: back over the floor it came from, and no further.
                    if self.back_m > 0. {
                        wish.walk[0] = -i.gait.slow;
                        self.back_m -= i.gait.slow * seconds;
                    } else {
                        wish.ended = Some(Outcome::GaveUp);
                    }
                } else if off.abs() > KICK_OFF_M {
                    // Turning on the spot moves the ball over to the foot, wherever the kick then goes.
                    wish.walk[2] = i.gait.turn.copysign(off);
                } else {
                    self.way.blind_s = 0.;
                    self.enter(Phase::Settle);
                }
                if i.ground.edge {
                    wish.walk = [0.; 3];
                    (wish.ended, wish.cue) = (Some(Outcome::Edge), Cue::of(Outcome::Edge));
                }
            }
            Phase::Go => {
                match self.way.steer(i, off.atan2(ahead.max(0.08)), far, gap < 0.12, seconds) {
                    Ok(walk) => wish.walk = walk,
                    Err(why) => (wish.ended, wish.cue) = (Some(why), Cue::of(why)),
                }
                if wish.walk[0] > 0. || !i.ground.floor {
                    wish.look = Look::Walking(at);
                }
            }
            // Asked in every step, also in the one that kicks: the pause begins anew after whatever was wrong.
            Phase::Settle if !i.may_kick() => {
                (self.phase_s, self.way.blind_s) = (0., self.way.blind_s + seconds);
                let why = match i.ground {
                    Ground { edge: true, .. } => Some(Outcome::Edge),
                    _ if self.way.blind_s < KICK_WAITS_S => None,
                    Ground { floor: false, .. } => Some(Outcome::Blind),
                    ground if !ground.is_clear() => Some(Outcome::Blocked),
                    _ => Some(Outcome::GaveUp),
                };
                (wish.ended, wish.cue) = (why, why.and_then(Cue::of));
            }
            Phase::Settle if self.phase_s > 0.6 && !i.is_busy => {
                // It may have swayed or the ball rolled while it came to a stand.
                if gap.abs() <= KICK_GAP_M + 0.02 && off.abs() <= KICK_OFF_M + 0.012 {
                    wish.skill = Some(if self.foot == 0 { SkillRequest::KickLeft } else { SkillRequest::KickRight });
                    (self.kicks, self.ball_was) = (self.kicks + 1, [at[0], at[1]]);
                    self.enter(Phase::Watch);
                } else {
                    self.enter(Phase::Go);
                }
            }
            Phase::Settle => {}
            Phase::Watch => {
                if i.ball.is_none_or(|ball| ball.age_s > 0.1) {
                    // It rolled out of view: up along the way it went.
                    let up = (self.phase_s / 1.6).min(1.);
                    wish.look = Look::To(look(0.25 * (up * TAU).sin(), 0.9 - 0.8 * up, 0.));
                }
                let hit = (at[0] - self.ball_was[0]).hypot(at[1] - self.ball_was[1]) > HIT_M;
                if hit && self.phase_s > 0.5 {
                    wish.cue = Some(Cue::Goal);
                    self.enter(Phase::Cheer);
                } else if self.phase_s > 2.5 && !i.is_busy {
                    if self.kicks < KICKS {
                        self.enter(Phase::Go);
                    } else {
                        (wish.ended, wish.cue) = (Some(Outcome::Missed), Cue::of(Outcome::Missed));
                    }
                }
            }
            Phase::Cheer => {
                wish.feel = Emotion::Celebrate;
                wish.ended = (self.phase_s > 2.2).then_some(Outcome::Done);
            }
        }
        wish
    }
}

/// Follows the music, or its own beat.
#[derive(Clone, Copy, Debug)]
struct Dance {
    /// Beats danced so far, and how fast.
    beats: f32,
    bpm: f32,
    /// It dances to every other beat.
    halves: bool,
    seconds: f32,
}

impl Default for Dance {
    fn default() -> Self {
        Self { beats: 0., bpm: OWN_BPM, halves: false, seconds: 0. }
    }
}

impl Dance {
    fn step(&mut self, beat: Option<Beat>, seconds: f32) -> Wish {
        self.seconds += seconds;
        self.beats += self.bpm / 60. * seconds;
        if let Some(Beat { bpm, phase }) = beat.filter(|beat| beat.phase.is_finite() && (40. ..=240.).contains(&beat.bpm)) {
            self.halves = bpm > HALVES_BPM[usize::from(!self.halves)];
            let every = if self.halves { 2. } else { 1. };
            self.bpm += (bpm / every - self.bpm) * (3. * seconds).min(1.);
            let late = (phase - self.beats * every + 0.5).rem_euclid(1.) - 0.5;
            self.beats += late / every * (4. * seconds).min(1.);
        }
        let part = self.beats.rem_euclid(1.);
        // In from standing, and out again.
        let share = self.seconds.min(DANCE_S - self.seconds).clamp(0., 1.);
        let (nod, swing, phrase) = ((part * TAU).cos(), (self.beats * PI).cos(), (self.beats * PI / 2.).sin());
        let mut wish = Wish::new(Look::To([0.; 4]), Emotion::Happy);
        wish.sway = [0.12 * swing, 0.20 * nod, 0.22 * phrase, 0.22 * swing].map(|v| v * share);
        // Deep knee bounce on the beat, big hip sway and torso groove with feet planted safely on the spot.
        wish.body = [share * -0.014 * (1. + nod), share * 0.13 * swing, share * 0.10 * phrase];
        // Snaps shut on the beat.
        wish.beak = if part > 0.7 { share * 0.7 * ((part - 0.7) / 0.3 * PI).sin() } else { 0. };
        const COLORS: [[f32; 3]; 4] = [[255., 90., 20.], [255., 30., 120.], [40., 90., 255.], [30., 220., 120.]];
        let color = COLORS[self.beats.rem_euclid(4.) as usize % 4];
        // It never goes dark in between: a soft pulse, no strobe.
        let bright = 0.4 + 0.6 * (-3. * part).exp();
        wish.lamp = Some(color.map(|v| (v * bright) as u8));
        wish.cue = (self.seconds <= seconds).then_some(Cue::Dances);
        wish.ended = (self.seconds >= DANCE_S).then_some(Outcome::Done);
        wish
    }
}

/// Finds the beat in how loud the microphone hears it: good enough for music with a drum. A real beat
/// tracker can take its place, see [`CompanionInputs::beat`].
#[derive(Clone, Copy, Debug, Default)]
pub struct BeatTracker {
    /// The loudness by and by, and in the last step.
    mean: f32,
    last: f32,
    /// Since the last stroke, s.
    since: f32,
    period: f32,
    phase: f32,
    /// Strokes that came when they were expected, less those that did not.
    trust: i8,
}

impl BeatTracker {
    pub fn hear(&mut self, level: f32, seconds: f32) {
        self.since += seconds;
        if self.period > 0. {
            self.phase = (self.phase + seconds / self.period).rem_euclid(1.);
        }
        let strikes = level > 1.4 * self.mean + 0.01 && level > 1.2 * self.last && self.since > 0.22;
        self.mean += (level - self.mean) * (seconds / 0.4).min(1.);
        self.last = level;
        if self.since > 3. {
            self.trust = 0;
        }
        if !strikes {
            return;
        }
        let mut gap = std::mem::take(&mut self.since);
        // One was not heard, or one too many.
        if self.trust > 0 && (gap / self.period - 2.).abs() < 0.25 {
            gap /= 2.;
        }
        if !(0.25..=1.5).contains(&gap) {
            return;
        }
        if self.period > 0. && (gap / self.period - 1.).abs() < 0.15 {
            self.trust = (self.trust + 1).min(8);
            self.period += 0.25 * (gap - self.period);
            self.phase -= 0.5 * wrap(self.phase * TAU) / TAU;
        } else {
            self.trust -= 1;
            if self.trust <= 0 {
                (self.period, self.phase, self.trust) = (gap, 0., 1);
            }
        }
    }

    pub fn beat(&self) -> Option<Beat> {
        (self.trust >= 4).then(|| Beat { bpm: 60. / self.period, phase: self.phase.rem_euclid(1.) })
    }
}
